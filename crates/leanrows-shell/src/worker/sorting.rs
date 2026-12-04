#[allow(
    clippy::wildcard_imports,
    reason = "private worker extension shares the worker's document and mailbox types"
)]
use super::*;
use leanrows_core::TextEncoding;
/// Prepares the sort folder and removes stale sort data once per process.
///
/// A failure is not cached: it fails only the sort that asked, and the next
/// sort tries again. Opening and viewing files never depend on this folder.
pub(super) fn default_sort_directory() -> io::Result<PathBuf> {
    use std::sync::OnceLock;
    static DIRECTORY: OnceLock<PathBuf> = OnceLock::new();
    if let Some(directory) = DIRECTORY.get() {
        return Ok(directory.clone());
    }
    #[cfg(windows)]
    let directory =
        prepare_windows_sort_directory_from(std::env::var_os("LOCALAPPDATA").as_deref())?;
    #[cfg(target_os = "macos")]
    let directory = prepare_unix_sort_directory_in(apple_sort_scratch_dir(
        std::env::var_os("HOME").as_deref(),
    )?)?;
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let directory = prepare_unix_sort_directory_from(
        std::env::var_os("XDG_CACHE_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )?;
    Ok(DIRECTORY.get_or_init(|| directory).clone())
}

#[cfg(windows)]
fn prepare_windows_sort_directory_from(
    local_app_data: Option<&std::ffi::OsStr>,
) -> io::Result<PathBuf> {
    let directory = windows_sort_scratch_dir(local_app_data);
    fs::create_dir_all(&directory)?;
    leanrows_core::recover_stale_sort_files(&directory).map_err(io::Error::other)?;
    Ok(directory)
}

#[cfg(any(all(not(windows), not(target_os = "macos")), test))]
fn prepare_unix_sort_directory_from(
    xdg_cache_home: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> io::Result<PathBuf> {
    prepare_unix_sort_directory_in(unix_sort_scratch_dir(xdg_cache_home, home)?)
}

/// Creates the application folder above `directory`, then the sort folder,
/// and removes stale sort data from it, for the Linux and the macOS rule
/// alike.
#[cfg(any(not(windows), test))]
fn prepare_unix_sort_directory_in(directory: PathBuf) -> io::Result<PathBuf> {
    if let Some(application) = directory.parent() {
        ensure_unix_application_scratch(application)?;
    }
    ensure_plain_directory(&directory)?;
    leanrows_core::recover_stale_sort_files(&directory).map_err(io::Error::other)?;
    Ok(directory)
}
pub(super) fn start_sort(
    runtime: &WorkerRuntime,
    document: &mut ActiveDocument,
    command: SortCommand,
) {
    if command.document_serial != document.serial
        || command.serial != runtime.latest_sort_serial.load(Ordering::Acquire)
    {
        return;
    }
    document.sort = None;
    document.reveal_rank = None;
    let committed = document.sort_state.as_ref().and_then(|s| s.committed);
    document.sort_state = Some(WorkerSortState {
        serial: command.serial,
        request: command.request,
        committed,
        phase: SortPhase::Extracting,
        scanned_bytes: 0,
        source_bytes: document.engine.progress().source_bytes(),
        error: None,
    });
    if let Some(request) = command.request {
        document.sort = Some(ActiveSort {
            serial: command.serial,
            request,
            generation: command.generation,
            session: None,
            source_memory: None,
            permit: None,
            last_emit: std::time::Instant::now(),
            source_check: SourceCheck::default(),
        });
    } else {
        let generation = runtime.cancellation.snapshot();
        runtime.apply_hidden_columns(&mut document.engine);
        match document
            .engine
            .snapshot(0, &runtime.cancellation, generation)
            .and_then(|s| {
                convert_cache(s).map_err(|e| DocumentEngineError::Io {
                    operation: "restore source rows",
                    source: io::Error::other(e),
                })
            }) {
            Ok(mut cache) => {
                if let Some(columns) = document.cache.columns.grow(cache.columns) {
                    cache.columns = columns;
                }
                document.cache = cache;
                document.order = None;
                if let Some(state) = &mut document.sort_state {
                    state.phase = SortPhase::Complete;
                    state.committed = None;
                }
            }
            Err(e) => sort_failed(document, e.to_string()),
        }
    }
    let _ = emit_active(runtime, document, current_document_phase(document), None);
}
/// Sort steps between checks of the source path. A step is 64 KiB of work,
/// so this is about 2 MiB of sorting. The retained handle already refuses
/// in-place writes, and a replaced path is caught here or, at the latest,
/// when the finished order is checked before it is shown.
const SORT_SOURCE_CHECK_STEPS: usize = 32;

/// Counts sort steps and says when the source path is due a check: on the
/// first step and then every `SORT_SOURCE_CHECK_STEPS`.
#[derive(Debug, Default)]
pub(super) struct SourceCheck {
    steps: usize,
}

impl SourceCheck {
    pub(super) fn due(&mut self) -> bool {
        let due = self.steps.is_multiple_of(SORT_SOURCE_CHECK_STEPS);
        self.steps = self.steps.wrapping_add(1);
        due
    }
}

/// Peak temporary disk per row: a merge pass holds two 128-byte copies of
/// every row's sort record.
const SORT_SCRATCH_BYTES_PER_ROW: u64 = 256;
/// Space a sort leaves free on the drive at its peak.
const SORT_FREE_SPACE_MARGIN: u64 = 64 * 1024 * 1024;

/// Rows the sort will read: the indexed count, or, while indexing is still
/// running, that count scaled up to the whole file.
fn expected_rows(rows: u64, complete: bool, scanned: u64, source: u64) -> u64 {
    if complete || scanned == 0 || scanned >= source {
        return rows;
    }
    let scaled = u128::from(rows) * u128::from(source) / u128::from(scanned);
    u64::try_from(scaled).unwrap_or(u64::MAX)
}

/// Refuses a sort before it starts when its temporary data cannot fit.
fn check_sort_space(rows: u64, quota_left: u64, quota: u64, free: u64) -> Result<(), String> {
    let needed = rows.saturating_mul(SORT_SCRATCH_BYTES_PER_ROW);
    if needed > quota {
        return Err(crate::localization::fill(
            crate::localization::english().sort_too_large,
            &[("needed", &size_text(needed)), ("limit", &size_text(quota))],
        ));
    }
    if needed > quota_left {
        return Err(crate::localization::english().sort_space_busy.to_owned());
    }
    let wanted = needed.saturating_add(SORT_FREE_SPACE_MARGIN);
    if wanted > free {
        return Err(crate::localization::fill(
            crate::localization::english().sort_disk_full,
            &[("needed", &size_text(wanted)), ("free", &size_text(free))],
        ));
    }
    Ok(())
}

/// Sizes as Windows Explorer shows them (binary units, labelled GB and MB).
fn size_text(bytes: u64) -> String {
    const MB: u128 = 1 << 20;
    const GB: u128 = 1 << 30;
    let bytes = u128::from(bytes);
    if bytes >= GB {
        let tenths = (bytes * 10).div_ceil(GB);
        format!("{}.{} GB", tenths / 10, tenths % 10)
    } else {
        format!("{} MB", bytes.div_ceil(MB))
    }
}

/// Applies `check_sort_space` to this document, the shared sort ledger and
/// the drive that holds the sort folder.
fn check_space_for(
    runtime: &WorkerRuntime,
    progress: DocumentProgress,
    directory: &Path,
) -> Result<(), String> {
    check_space_for_platform(
        &runtime.coordinator.resources(),
        runtime.platform.as_ref(),
        progress,
        directory,
    )
}

fn check_space_for_platform(
    resources: &leanrows_core::SortResources,
    platform: &dyn PlatformHooks,
    progress: DocumentProgress,
    directory: &Path,
) -> Result<(), String> {
    check_sort_space(
        expected_rows(
            progress.row_count(),
            progress.is_complete(),
            progress.scanned_bytes(),
            progress.source_bytes(),
        ),
        resources
            .disk_limit()
            .saturating_sub(resources.disk_bytes()),
        resources.disk_limit(),
        // If the platform cannot report free space, the sort still runs and
        // fails cleanly should the drive fill.
        platform.free_disk_bytes(directory).unwrap_or(u64::MAX),
    )
}

fn sort_failed(document: &mut ActiveDocument, message: String) {
    document.sort = None;
    if let Some(state) = &mut document.sort_state {
        state.phase = SortPhase::Cancelled;
        state.error = Some(bounded_query_message(message));
    }
}
/// A sort in progress: of a text document's records, or of a worksheet's
/// rows.
pub(super) enum SortWork {
    Text(Box<SortSession<DocumentQuerySource>>),
    Xlsx(XlsxSortSession),
}

impl SortWork {
    fn advance(
        &mut self,
        engine: &DocumentEngine,
        token: &leanrows_core::CancellationToken,
        generation: leanrows_core::CancellationGeneration,
    ) -> Result<leanrows_core::SortStep, leanrows_core::SortError> {
        match self {
            Self::Text(session) => session.advance(token, generation),
            Self::Xlsx(session) => {
                let (source, workbook, _) = engine
                    .xlsx_sort_parts()
                    .ok_or(leanrows_core::SortError::InvalidConfig)?;
                session.advance(source, workbook, token, generation)
            }
        }
    }

    fn into_order(self) -> Result<SortedOrder, leanrows_core::SortError> {
        match self {
            Self::Text(session) => session.into_order(),
            Self::Xlsx(session) => session.into_order(),
        }
    }
}

/// Reserves the source buffer, checks the space and starts the sort: a
/// worksheet is read once into the sort's own files and sorted from them; a
/// text document is sorted from a cloned handle.
fn start_session(
    runtime: &WorkerRuntime,
    engine: &DocumentEngine,
    active: &mut ActiveSort,
) -> Result<SortWork, String> {
    active.source_memory = Some(
        runtime
            .coordinator
            .resources()
            .reserve_memory(64 * 1024)
            .map_err(|e| e.to_string())?,
    );
    let directory = default_sort_directory().map_err(|e| e.to_string())?;
    check_space_for(runtime, engine.progress(), &directory)?;
    let settings = |format, encoding| SortConfig {
        format,
        encoding,
        request: active.request,
        batch_capacity: 8192,
        merge_fan_in: 64,
        step_bytes: 64 * 1024,
    };
    if let Some((source, workbook, sheet)) = engine.xlsx_sort_parts() {
        return XlsxSortSession::new(
            source,
            workbook,
            sheet,
            // A workbook's cell text, and so its sort keys, is UTF-8.
            settings(leanrows_core::ViewportFormat::Lines, TextEncoding::Utf8),
            runtime.coordinator.resources(),
            &directory,
        )
        .map(SortWork::Xlsx)
        .map_err(|e| e.to_string());
    }
    // A text document: the sort reads it through a cloned handle, as Find
    // does. Workbooks never get here; they took the branch above.
    let (source, format) = engine.query_plan().map_err(|e| e.to_string())?.into_parts();
    SortSession::new(
        source,
        settings(
            format,
            engine
                .encoding()
                .map_or(TextEncoding::Utf8, |encoding| encoding.encoding),
        ),
        runtime.coordinator.resources(),
        &directory,
    )
    .map(|session| SortWork::Text(Box::new(session)))
    .map_err(|e| e.to_string())
}

pub(super) fn advance_sort(runtime: &WorkerRuntime, document: &mut ActiveDocument) {
    let Some(active) = &mut document.sort else {
        return;
    };
    if !is_latest(&runtime.latest_sort_serial, active.serial)
        || runtime.sort_cancellation.is_cancelled(active.generation)
    {
        document.sort = None;
        if let Some(state) = &mut document.sort_state {
            state.phase = SortPhase::Cancelled;
        }
        let _ = emit_active(runtime, document, current_document_phase(document), None);
        return;
    }
    if active.permit.is_none() {
        active.permit = runtime.coordinator.try_acquire(active.serial);
        if active.permit.is_none() {
            std::thread::sleep(Duration::from_millis(2));
            return;
        }
    }
    if active.session.is_none() {
        let result = start_session(runtime, &document.engine, active);
        match result {
            Ok(session) => active.session = Some(session),
            Err(e) => {
                sort_failed(document, e);
                let _ = emit_active(runtime, document, current_document_phase(document), None);
                return;
            }
        }
    }
    let Some(session) = active.session.as_mut() else {
        return;
    };
    let source_check = &mut active.source_check;
    let result = session
        .advance(
            &document.engine,
            &runtime.sort_cancellation,
            active.generation,
        )
        .and_then(|step| {
            if source_check.due() || step.phase == SortPhase::Complete {
                document
                    .engine
                    .validate_query_snapshot()
                    .map_err(|e| leanrows_core::SortError::Io(io::Error::other(e)))?;
            }
            Ok(step)
        });
    match result {
        Err(e) => {
            sort_failed(document, e.to_string());
            let _ = emit_active(runtime, document, current_document_phase(document), None);
        }
        Ok(step) => {
            if let Some(state) = &mut document.sort_state {
                state.phase = step.phase;
                state.scanned_bytes = step.scanned_bytes;
                state.source_bytes = step.source_bytes;
            }
            if step.phase == SortPhase::Complete {
                complete_sort(runtime, document);
            } else if active.last_emit.elapsed() >= Duration::from_millis(100) {
                active.last_emit = std::time::Instant::now();
                let _ = emit_active(runtime, document, current_document_phase(document), None);
            }
        }
    }
}
fn complete_sort(runtime: &WorkerRuntime, document: &mut ActiveDocument) {
    let Some(mut active) = document.sort.take() else {
        return;
    };
    if !is_latest(&runtime.latest_sort_serial, active.serial)
        || runtime.sort_cancellation.is_cancelled(active.generation)
    {
        sort_failed(
            document,
            crate::localization::english()
                .sort_cancelled_reason
                .to_owned(),
        );
        let _ = emit_active(runtime, document, current_document_phase(document), None);
        return;
    }
    let Some(session) = active.session.take() else {
        return;
    };
    runtime.apply_hidden_columns(&mut document.engine);
    let result = prepare_sort_if_current(
        &runtime.latest_sort_serial,
        &runtime.sort_cancellation,
        active.serial,
        active.generation,
        || {
            document
                .engine
                .validate_query_snapshot()
                .map_err(|e| e.to_string())?;
            let order = session.into_order().map_err(|e| e.to_string())?;
            let snapshot = document
                .engine
                .snapshot_ordered(
                    &order,
                    0,
                    &runtime.cancellation,
                    runtime.cancellation.snapshot(),
                )
                .map_err(|e| e.to_string())?;
            let mut cache = convert_cache(snapshot).map_err(|e| e.to_string())?;
            cache.columns = document
                .cache
                .columns
                .grow(cache.columns)
                .ok_or_else(|| "sorted columns changed shape".to_owned())?;
            document
                .engine
                .validate_query_snapshot()
                .map_err(|e| e.to_string())?;
            Ok::<_, String>((order, cache))
        },
    );
    match result {
        Ok(Some((order, cache))) => {
            document.cache = cache;
            document.order = Some(order);
            document.reveal_rank = None;
            if let Some(state) = &mut document.sort_state {
                state.phase = SortPhase::Complete;
                state.committed = Some(active.request);
            }
        }
        Ok(None) => sort_failed(
            document,
            crate::localization::english()
                .sort_cancelled_reason
                .to_owned(),
        ),
        Err(e) => sort_failed(document, e),
    }
    let _ = emit_active(runtime, document, current_document_phase(document), None);
}
/// Whether `serial` is still this tab's newest sort request. Sorts in other
/// tabs never supersede it.
fn is_latest(latest: &AtomicU64, serial: u64) -> bool {
    latest.load(Ordering::Acquire) == serial
}
fn prepare_sort_if_current<T>(
    latest: &AtomicU64,
    cancellation: &CancellationToken,
    serial: u64,
    generation: CancellationGeneration,
    prepare: impl FnOnce() -> Result<T, String>,
) -> Result<Option<T>, String> {
    if !is_latest(latest, serial) || cancellation.is_cancelled(generation) {
        return Ok(None);
    }
    let prepared = prepare()?;
    if !is_latest(latest, serial) || cancellation.is_cancelled(generation) {
        return Ok(None);
    }
    Ok(Some(prepared))
}
#[cfg(test)]
mod tests {
    use super::*;
    const QUOTA: u64 = 8 * 1024 * 1024 * 1024;
    #[test]
    fn the_source_path_is_checked_every_32_sort_steps() {
        // Opening the path again after every 64 KiB step cost about 10 s of a
        // 10M-row sort; the handle already refuses in-place writes, and the
        // finished order is always checked before it is shown.
        let mut check = SourceCheck::default();
        let due: Vec<bool> = (0..70).map(|_| check.due()).collect();
        for (step, due) in due.iter().enumerate() {
            assert_eq!(
                *due,
                step.is_multiple_of(SORT_SOURCE_CHECK_STEPS),
                "step {step}"
            );
        }
        assert_eq!(SORT_SOURCE_CHECK_STEPS, 32);
    }

    #[test]
    fn sort_space_check_refuses_one_byte_short_of_free_space() {
        let rows = 1_000_000;
        let needed = rows * 256 + 64 * 1024 * 1024;
        assert_eq!(check_sort_space(rows, QUOTA, QUOTA, needed), Ok(()));
        let refused = check_sort_space(rows, QUOTA, QUOTA, needed - 1);
        assert!(
            refused
                .as_ref()
                .is_err_and(|m| m.contains("free disk space")),
            "{refused:?}"
        );
    }
    #[test]
    fn sort_space_check_refuses_files_over_the_sort_limit() {
        let rows = QUOTA / 256;
        assert_eq!(check_sort_space(rows, QUOTA, QUOTA, u64::MAX), Ok(()));
        let refused = check_sort_space(rows + 1, QUOTA, QUOTA, u64::MAX);
        assert!(
            refused.as_ref().is_err_and(|m| m.contains("too large")),
            "{refused:?}"
        );
    }
    #[test]
    fn sort_space_check_refuses_when_other_sorted_views_hold_the_space() {
        let rows = 1_000;
        assert_eq!(check_sort_space(rows, rows * 256, QUOTA, u64::MAX), Ok(()));
        let refused = check_sort_space(rows, rows * 256 - 1, QUOTA, u64::MAX);
        assert!(
            refused.as_ref().is_err_and(|m| m.contains("restore")),
            "{refused:?}"
        );
    }
    #[test]
    fn expected_rows_scales_a_partial_index_to_the_whole_file() {
        assert_eq!(expected_rows(10, true, 50, 100), 10);
        assert_eq!(expected_rows(10, false, 50, 100), 20);
        assert_eq!(expected_rows(10, false, 0, 100), 10);
        assert_eq!(expected_rows(u64::MAX, false, 1, 2), u64::MAX);
    }
    #[test]
    fn sizes_read_like_explorer() {
        assert_eq!(size_text(QUOTA), "8.0 GB");
        assert_eq!(size_text(256_000_000), "245 MB");
        assert_eq!(size_text(2_560_000_000), "2.4 GB");
    }
    #[test]
    fn final_viewport_cancellation_preserves_published_order() -> Result<(), String> {
        for superseded in [false, true] {
            let latest = AtomicU64::new(7);
            let serial = 7;
            let token = CancellationToken::new();
            let generation = token.snapshot();
            let mut displayed = vec![2, 0, 1];
            let prepared = prepare_sort_if_current(&latest, &token, serial, generation, || {
                // Cancellation arrives while the final viewport is being prepared.
                let next = vec![1, 0, 2];
                if superseded {
                    latest.store(8, Ordering::Release);
                } else {
                    token.cancel();
                }
                Ok(next)
            })?;
            if let Some(next) = prepared {
                displayed = next;
            }
            assert_eq!(displayed, vec![2, 0, 1]);
        }
        Ok(())
    }

    #[test]
    fn sort_scratch_directory_rules_cover_xdg_home_and_windows()
    -> Result<(), Box<dyn std::error::Error>> {
        let xdg_root = std::env::temp_dir().join("leanrows-sort-xdg-test");
        let home_root = std::env::temp_dir().join("leanrows-sort-home-test");

        assert_eq!(
            unix_sort_scratch_dir(Some(xdg_root.as_os_str()), Some(home_root.as_os_str()),)?,
            xdg_root.join("leanrows").join("sort-cache")
        );
        assert_eq!(
            unix_sort_scratch_dir(None, Some(home_root.as_os_str()))?,
            home_root.join(".cache").join("leanrows").join("sort-cache")
        );
        assert_eq!(
            unix_sort_scratch_dir(Some(std::ffi::OsStr::new("")), Some(home_root.as_os_str()),)?,
            home_root.join(".cache").join("leanrows").join("sort-cache")
        );

        let unset_err = unix_sort_scratch_dir(None, None)
            .err()
            .ok_or("expected error when XDG_CACHE_HOME and HOME are unset")?;
        assert_eq!(unset_err.kind(), io::ErrorKind::NotFound);

        let local_app_data = PathBuf::from(r"C:\Users\Tester\AppData\Local");
        assert_eq!(
            windows_sort_scratch_dir(Some(local_app_data.as_os_str())),
            local_app_data.join("LeanRows").join("sort-cache")
        );
        assert_eq!(
            windows_sort_scratch_dir(None),
            std::env::temp_dir().join("LeanRows").join("sort-cache")
        );
        assert_eq!(
            windows_sort_scratch_dir(Some(std::ffi::OsStr::new(""))),
            std::env::temp_dir().join("LeanRows").join("sort-cache")
        );
        #[cfg(windows)]
        if let Some(live_local_app_data) = std::env::var_os("LOCALAPPDATA")
            && !live_local_app_data.is_empty()
        {
            assert_eq!(
                default_sort_directory()?,
                PathBuf::from(live_local_app_data)
                    .join("LeanRows")
                    .join("sort-cache")
            );
        }

        let fake_home = crate::worker::tests::TempDirectory::new()?;
        let home_sort = prepare_unix_sort_directory_from(None, Some(fake_home.path().as_os_str()))?;
        assert_eq!(
            home_sort,
            fake_home
                .path()
                .join(".cache")
                .join("leanrows")
                .join("sort-cache")
        );
        assert!(home_sort.is_dir());

        let fake_xdg = crate::worker::tests::TempDirectory::new()?;
        let xdg_sort = prepare_unix_sort_directory_from(
            Some(fake_xdg.path().as_os_str()),
            Some(fake_home.path().as_os_str()),
        )?;
        assert_eq!(
            xdg_sort,
            fake_xdg.path().join("leanrows").join("sort-cache")
        );
        assert!(xdg_sort.is_dir());
        Ok(())
    }

    #[test]
    fn sort_space_check_uses_injected_platform_free_disk_bytes()
    -> Result<(), Box<dyn std::error::Error>> {
        #[derive(Debug)]
        struct InjectedSpacePlatform(std::sync::atomic::AtomicU64);

        impl PlatformHooks for InjectedSpacePlatform {
            fn free_disk_bytes(&self, _directory: &Path) -> io::Result<u64> {
                Ok(self.0.load(Ordering::Acquire))
            }
        }

        let fixture = crate::worker::tests::TempFixture::file("csv", b"b,2\na,1\n")?;
        let token = CancellationToken::new();
        let (engine, _) = DocumentEngine::open_sheet_with_options(
            fixture.path(),
            OpenChoices::default(),
            CellEncoding::Utf8,
            portable_platform(),
            &token,
            token.snapshot(),
        )?
        .into_parts();
        let progress = engine.progress();
        let resources = leanrows_core::SortResources::new(64 * 1024 * 1024, QUOTA);
        let needed = progress.row_count() * SORT_SCRATCH_BYTES_PER_ROW + SORT_FREE_SPACE_MARGIN;

        let short = InjectedSpacePlatform(AtomicU64::new(needed - 1));
        let refused =
            check_space_for_platform(&resources, &short, progress, std::env::temp_dir().as_path());
        assert!(
            refused
                .as_ref()
                .is_err_and(|m| m.contains("free disk space")),
            "{refused:?}"
        );

        let exact = InjectedSpacePlatform(AtomicU64::new(needed));
        assert_eq!(
            check_space_for_platform(&resources, &exact, progress, std::env::temp_dir().as_path()),
            Ok(())
        );
        Ok(())
    }
}
