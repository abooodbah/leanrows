//! Bounded adapter between the core record engine and the native row cache.
//!
//! This module owns no threads or Win32 controls. A worker opens one document,
//! performs one cooperative scan step at a time, and transfers immutable
//! `UiRowSnapshot` values to the UI thread.

use core::fmt;
use std::cell::{Cell, RefCell};
#[cfg_attr(not(windows), allow(unused_imports))]
use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use leanrows_core::{
    BudgetError, CancellationGeneration, CancellationToken, Checkpoint, CheckpointLookup,
    CsvDiagnostic, Decoded, DocumentFormat, EngineLimits, FieldProjectionError,
    FieldProjectionLimits, FileSource, ManagedMemoryBudget, PositionedRead, RecordPreview,
    SEPARATOR_SAMPLE_BYTES, ScanSession, ScanSessionConfig, ScanSessionError, ScanStepStatus,
    Separator, SeparatorEvidence, SourceChange, SourceFingerprint, TextEncoding, ViewportError,
    ViewportFormat, XlsxError, XlsxLimits, XlsxRow, XlsxRowLimits, XlsxScanStatus, XlsxSheetScan,
    XlsxWorkbook, project_delimited_record, read_viewport,
};

use crate::columns::HiddenColumns;
use crate::places::{FileKey, HEAD_BYTES, Hash};
use crate::platform::{PlatformHooks, portable_platform};

const INDEX_CAPACITY: usize = 4_096;
const INITIAL_ROW_STRIDE: u64 = 1_024;
const READ_BUFFER_BYTES: usize = 64 * 1_024;
const READ_BUFFER_BYTES_U64: u64 = 64 * 1_024;
const CANCELLATION_CHECK_BYTES: usize = 16 * 1_024;
const MAX_SCAN_STEP_BYTES: usize = 64 * 1_024;
pub(crate) const MAX_VIEWPORT_ROWS: usize = 128;
const MAX_RECORD_PREVIEW_BYTES: usize = 4 * 1_024;
const MAX_VIEWPORT_PAYLOAD_BYTES: usize = MAX_VIEWPORT_ROWS * MAX_RECORD_PREVIEW_BYTES;
const VIEWPORT_SCRATCH_BYTES: usize = 128 * 1_024;
const CHECKPOINT_BUDGET_BYTES: usize =
    INDEX_CAPACITY * std::mem::size_of::<leanrows_core::Checkpoint>();
const CORE_OPERATION_BUDGET_BYTES: usize = 1_024 * 1_024;
const MAX_PROJECTED_FIELDS: usize = 64;
// Every projected field can be hidden, one bit each.
const _: () = assert!(MAX_PROJECTED_FIELDS == crate::columns::MAX_HIDDEN_COLUMN);
const MAX_DECODED_BYTES_PER_FIELD: usize = 1_024;
const MAX_DECODED_BYTES_PER_ROW: usize = MAX_RECORD_PREVIEW_BYTES;

/// Maximum retained preview code units/bytes, excluding any terminal NUL.
pub const MAX_PREVIEW_UTF16_UNITS: usize = 1_024;
const MAX_ROW_NUMBER_UTF16_UNITS: usize = 20;
const MAX_PATH_STORAGE_BYTES: usize = 64 * 1_024;
const STRONG_PATH_CHECK_BYTES: u64 = 4 * 1_024 * 1_024;
/// The bytes on each side of an anchor that its evidence covers.
const ANCHOR_EVIDENCE_BYTES: usize = 128;
/// The first and the last bytes of a snapshot that are compared again when
/// the file has grown, to tell an append from a longer rewrite.
const GROWTH_EVIDENCE_BYTES: usize = 4 * 1_024;

/// Target representation produced by the engine for display cell payloads.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CellEncoding {
    /// NUL-terminated UTF-16 code units for the Win32 virtual list view.
    #[default]
    Utf16,
    /// Native UTF-8 strings for Unix/GTK virtual grid rendering.
    Utf8,
}

/// A successfully opened document plus its immediately usable first viewport.
pub struct OpenedDocument {
    engine: DocumentEngine,
    first_snapshot: UiRowSnapshot,
}

/// A query-only clone of the retained document handle and its format.
///
/// The source wrapper revalidates both the cloned handle and the selected path
/// whenever the core query engine captures a fingerprint. This keeps an
/// atomic path replacement from silently searching a different snapshot than
/// the rows already displayed by the document worker.
pub struct DocumentQueryPlan {
    source: DocumentQuerySource,
    format: ViewportFormat,
}

impl DocumentQueryPlan {
    #[must_use]
    pub fn into_parts(self) -> (DocumentQuerySource, ViewportFormat) {
        (self.source, self.format)
    }
}

/// A positioned source tied to the exact document snapshot retained at open.
pub struct DocumentQuerySource {
    source: FileSource,
    read_cache: RefCell<QueryReadCache>,
    path: PathBuf,
    source_snapshot: SourceFingerprint,
    handle_snapshot: Option<SourceFingerprint>,
    platform: Arc<dyn PlatformHooks>,
    integrity_failed: Cell<bool>,
}

impl fmt::Debug for DocumentQuerySource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DocumentQuerySource")
            .field("source", &self.source)
            .field("path", &self.path)
            .field("source_snapshot", &self.source_snapshot)
            .field("handle_snapshot", &self.handle_snapshot)
            .field("integrity_failed", &self.integrity_failed)
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
struct QueryReadCache {
    bytes: Vec<u8>,
    start: u64,
    valid: usize,
    loaded: bool,
}

impl QueryReadCache {
    fn new() -> Result<Self, DocumentEngineError> {
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(READ_BUFFER_BYTES)
            .map_err(|_| DocumentEngineError::AllocationUnavailable)?;
        bytes.resize(READ_BUFFER_BYTES, 0);
        Ok(Self {
            bytes,
            start: 0,
            valid: 0,
            loaded: false,
        })
    }

    fn read_at(
        &mut self,
        source: &FileSource,
        offset: u64,
        destination: &mut [u8],
    ) -> io::Result<usize> {
        if destination.is_empty() {
            return Ok(0);
        }
        let valid_u64 = u64::try_from(self.valid).map_err(io::Error::other)?;
        let end = self
            .start
            .checked_add(valid_u64)
            .ok_or_else(|| io::Error::other("query read-cache address overflow"))?;
        if !self.loaded || offset < self.start || offset >= end {
            self.start = (offset / READ_BUFFER_BYTES_U64) * READ_BUFFER_BYTES_U64;
            self.valid = source.read_at(self.start, &mut self.bytes)?;
            if self.valid > self.bytes.len() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "query source returned more bytes than the fixed cache buffer",
                ));
            }
            self.loaded = true;
        }
        let relative_u64 = offset
            .checked_sub(self.start)
            .ok_or_else(|| io::Error::other("query read-cache offset moved backwards"))?;
        let relative = usize::try_from(relative_u64).map_err(io::Error::other)?;
        if relative >= self.valid {
            return Ok(0);
        }
        let count = destination.len().min(self.valid - relative);
        destination[..count].copy_from_slice(&self.bytes[relative..relative + count]);
        Ok(count)
    }
}

impl DocumentQuerySource {
    fn verify_handle(&self) -> io::Result<SourceFingerprint> {
        if self.integrity_failed.get() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "query source snapshot integrity was previously lost",
            ));
        }

        // The worker performs the expensive path/file-ID validation after
        // every fixed query quantum and publishes no match before it, so a
        // rewritten file is caught there. Returning the captured evidence
        // here avoids one metadata syscall for every short logical record.
        #[cfg(windows)]
        return Ok(self.source_snapshot);

        #[cfg(not(windows))]
        let handle_fingerprint = self.source.fingerprint()?;
        #[cfg(not(windows))]
        self.reject_change(
            self.source_snapshot.compare(handle_fingerprint),
            handle_fingerprint.size(),
        )?;
        #[cfg(not(windows))]
        Ok(self.source_snapshot)
    }

    fn verify_strong_source(&self) -> io::Result<SourceFingerprint> {
        let entry_metadata = fs::symlink_metadata(&self.path)?;
        if !entry_metadata.is_file() || metadata_is_reparse(&entry_metadata) {
            self.integrity_failed.set(true);
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "query source path is no longer the retained regular file",
            ));
        }

        if let Some(expected) = self.handle_snapshot {
            let handle_evidence = self
                .platform
                .capture_handle_fingerprint(self.source.as_file())?;
            let change = match handle_evidence {
                Some(actual) => expected.compare(actual),
                None => SourceChange::EvidenceLost,
            };
            let actual_size =
                handle_evidence.map_or(self.source_snapshot.size(), SourceFingerprint::size);
            self.reject_change(change, actual_size)?;

            let path_file = open_source_file(&self.path, DocumentAccess::Shared)?;
            let path_metadata = path_file.metadata()?;
            if !path_metadata.is_file() || metadata_is_reparse(&path_metadata) {
                self.integrity_failed.set(true);
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "query source path is no longer the retained regular file",
                ));
            }
            let path_evidence = self.platform.capture_handle_fingerprint(&path_file)?;
            let change = match path_evidence {
                Some(actual) => expected.compare(actual),
                None => SourceChange::EvidenceLost,
            };
            let actual_size = path_evidence.map_or(path_metadata.len(), SourceFingerprint::size);
            self.reject_change(change, actual_size)?;
        }

        // Check path identity before handle revision so POSIX rename(2) ctime
        // bumps on the unlinked inode never mask IdentityChanged.
        let path_fingerprint = FileSource::fingerprint_path(&self.path)?;
        self.reject_change(
            self.source_snapshot.compare(path_fingerprint),
            path_fingerprint.size(),
        )?;

        let handle_fingerprint = self.source.fingerprint()?;
        if handle_fingerprint.size() < path_fingerprint.size() {
            self.reject_change(SourceChange::IdentityChanged, path_fingerprint.size())?;
        }
        self.reject_change(
            self.source_snapshot.compare(handle_fingerprint),
            handle_fingerprint.size(),
        )?;

        Ok(handle_fingerprint)
    }

    fn reject_change(&self, change: SourceChange, actual_size: u64) -> io::Result<()> {
        // A search covers the snapshot it began with. Rows appended since are
        // after its end.
        if matches!(change, SourceChange::Unchanged | SourceChange::Grew) {
            return Ok(());
        }
        self.integrity_failed.set(true);
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "query source changed ({change:?}) from {} to {actual_size} bytes",
                self.source_snapshot.size()
            ),
        ))
    }
}

impl PositionedRead for DocumentQuerySource {
    fn size(&self) -> io::Result<u64> {
        self.verify_handle().map(SourceFingerprint::size)
    }

    fn fingerprint(&self) -> io::Result<SourceFingerprint> {
        self.verify_handle()
    }

    fn read_at(&self, offset: u64, destination: &mut [u8]) -> io::Result<usize> {
        // QuerySession captures this wrapper's strong fingerprint immediately
        // before and after every positioned read. Keeping the read itself free
        // of duplicate path opens preserves the fixed-quantum throughput.
        self.read_cache
            .try_borrow_mut()
            .map_err(|_| io::Error::other("query read cache is already borrowed"))?
            .read_at(&self.source, offset, destination)
    }
}

impl OpenedDocument {
    /// Moves the state into a worker with the first viewport ready for delivery.
    #[must_use]
    pub fn into_parts(self) -> (DocumentEngine, UiRowSnapshot) {
        (self.engine, self.first_snapshot)
    }
}

/// What a path's extension selects: a row-text format or a workbook.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DocumentKind {
    Text(DocumentFormat),
    Xlsx,
}

/// A visible worksheet that can be shown.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SheetChoice {
    pub index: usize,
    pub name: String,
}

/// What the reader chose for one open of a file. `None` leaves the choice
/// to the file: the first visible sheet, the detected separator.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct OpenChoices {
    /// A workbook's sheet, by its workbook index.
    pub sheet: Option<usize>,
    /// The separator of a `.csv` or `.tsv` file.
    pub separator: Option<Separator>,
    /// The encoding of a text file.
    pub encoding: Option<TextEncoding>,
}

/// How an open text document's encoding was decided.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EncodingOrigin {
    /// UTF-8, the default: the first bytes are UTF-8 or say nothing else.
    Default,
    /// The first bytes are not UTF-8 and hold no UTF-8 character.
    Sample,
    /// The reader chose it in the More menu.
    Chosen,
}

/// The encoding a text document is read with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DocumentEncoding {
    pub encoding: TextEncoding,
    pub origin: EncodingOrigin,
}

impl DocumentEncoding {
    /// The reader's choice, or what the first bytes say.
    fn decide(chosen: Option<TextEncoding>, sample: Option<&Sample>) -> Self {
        match (chosen, sample) {
            (Some(encoding), _) => Self {
                encoding,
                origin: EncodingOrigin::Chosen,
            },
            (None, Some(sample)) => {
                let encoding = leanrows_core::detect_encoding(&sample.bytes, sample.whole_file);
                Self {
                    encoding,
                    origin: if encoding == TextEncoding::Utf8 {
                        EncodingOrigin::Default
                    } else {
                        EncodingOrigin::Sample
                    },
                }
            }
            (None, None) => Self {
                encoding: TextEncoding::Utf8,
                origin: EncodingOrigin::Default,
            },
        }
    }
}

/// The first bytes of a text file, read once when it opens for both the
/// encoding and the separator.
struct Sample {
    bytes: Vec<u8>,
    whole_file: bool,
}

/// How an open document's separator was decided.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SeparatorOrigin {
    /// The extension's: tab for `.tsv`, or comma when nothing in a `.csv`
    /// sample decided.
    Extension,
    /// The sample's records split most consistently with it.
    Sample,
    /// The first line of the file is `sep=` and the separator.
    SepLine,
    /// The reader chose it in the More menu.
    Chosen,
}

/// The separator a delimited document is read with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DocumentSeparator {
    pub separator: Separator,
    pub origin: SeparatorOrigin,
    /// The extension's separator: comma for `.csv`, tab for `.tsv`.
    pub extension_default: Separator,
}

impl DocumentSeparator {
    /// The separator for a text document of `format`: the reader's choice,
    /// tab for `.tsv`, or what the first bytes of a `.csv` say. Line formats
    /// have none. A `.csv` without a choice always has a sample.
    fn decide(
        format: DocumentFormat,
        chosen: Option<Separator>,
        sample: Option<&Sample>,
    ) -> Option<Self> {
        let extension_default = match format {
            DocumentFormat::Csv => Separator::Comma,
            DocumentFormat::Tsv => Separator::Tab,
            DocumentFormat::Jsonl | DocumentFormat::Log => return None,
        };
        let (separator, origin) = match (chosen, format) {
            (Some(chosen), _) => (chosen, SeparatorOrigin::Chosen),
            (None, DocumentFormat::Csv) => {
                let guess = sample.map_or_else(
                    || leanrows_core::detect_separator(&[], false),
                    |sample| leanrows_core::detect_separator(&sample.bytes, sample.whole_file),
                );
                let origin = match guess.evidence() {
                    SeparatorEvidence::SepLine => SeparatorOrigin::SepLine,
                    SeparatorEvidence::Sample => SeparatorOrigin::Sample,
                    SeparatorEvidence::Default => SeparatorOrigin::Extension,
                };
                (guess.separator(), origin)
            }
            (None, _) => (extension_default, SeparatorOrigin::Extension),
        };
        Some(Self {
            separator,
            origin,
            extension_default,
        })
    }

    /// The boundary and field rules a text document is read with: this
    /// separator's dialect, or lines when there is no separator. Display,
    /// hidden columns, Find and sort all take them from here.
    const fn rules(separator: Option<Self>) -> ViewportFormat {
        match separator {
            Some(separator) => ViewportFormat::Delimited(separator.separator.dialect()),
            None => ViewportFormat::Lines,
        }
    }
}

/// Reads at most the first `limit` bytes of the snapshot, and whether they
/// are the whole file.
fn read_sample(
    source: &FileSource,
    size: u64,
    limit: usize,
) -> Result<Sample, DocumentEngineError> {
    let length = usize::try_from(size).unwrap_or(usize::MAX).min(limit);
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(length)
        .map_err(|_| DocumentEngineError::AllocationUnavailable)?;
    bytes.resize(length, 0);
    let mut filled = 0;
    while filled < length {
        let offset = u64::try_from(filled).map_err(|_| DocumentEngineError::ArithmeticOverflow)?;
        let count = source
            .read_at(offset, &mut bytes[filled..])
            .map_err(|source| DocumentEngineError::Io {
                operation: "read the first bytes of the file",
                source,
            })?;
        if count == 0 || count > length - filled {
            return Err(DocumentEngineError::Io {
                operation: "read the first bytes of the file",
                source: io::Error::from(io::ErrorKind::UnexpectedEof),
            });
        }
        filled += count;
    }
    let whole_file = u64::try_from(length).is_ok_and(|length| length == size);
    Ok(Sample { bytes, whole_file })
}

/// The format-specific part of an open document.
#[allow(
    clippy::large_enum_variant,
    reason = "one value per open document; boxing the scan session buys nothing"
)]
enum DocumentContent {
    Text {
        /// The extension's format; the separator decides how it is read.
        format: DocumentFormat,
        separator: Option<DocumentSeparator>,
        encoding: DocumentEncoding,
        scan: ScanSession,
    },
    Xlsx(Box<XlsxContent>),
}

struct XlsxContent {
    workbook: XlsxWorkbook,
    scan: XlsxSheetScan,
    sheets: Vec<SheetChoice>,
}

/// One read-only document and its incrementally built core index.
pub struct DocumentEngine {
    path: PathBuf,
    source: FileSource,
    source_snapshot: SourceFingerprint,
    handle_snapshot: Option<SourceFingerprint>,
    platform: Arc<dyn PlatformHooks>,
    cell_encoding: CellEncoding,
    content: DocumentContent,
    viewport_limits: EngineLimits,
    projection_limits: FieldProjectionLimits,
    integrity_failed: Cell<bool>,
    bytes_since_strong_path_check: u64,
    /// The reader's choices, to decide the rest again as the file grows.
    choices: OpenChoices,
    /// The hash of the snapshot's first and last bytes, for a text file.
    growth_evidence: u64,
    /// The size the file was last seen at with `growth_evidence` unchanged.
    proven_size: Cell<u64>,
    /// Fields the next viewports leave empty instead of decoding.
    hidden: HiddenColumns,
    /// What recognises the file when it opens again.
    key: FileKey,
    /// A row start from the last time this file was open, while the scan has
    /// not reached it. Viewports at and after it start from it.
    anchor: Option<Checkpoint>,
}

/// What [`DocumentEngine::follow`] found.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceUpdate {
    Unchanged,
    /// Bytes were added. The scan goes on with them.
    Grew,
    /// Bytes were added and the first bytes now say another separator or
    /// encoding, so the file has to be opened again.
    Reopen,
}

/// What other programs may do to a file while it is open here.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DocumentAccess {
    /// Text files: others may write, and the engine follows or notices.
    Shared,
    /// Workbooks: a part is read from offsets the package's directory gave,
    /// so nobody may write on Windows. Saving replaces the file.
    NoWriters,
}

impl DocumentAccess {
    const fn of(kind: DocumentKind) -> Self {
        match kind {
            DocumentKind::Text(_) => Self::Shared,
            DocumentKind::Xlsx => Self::NoWriters,
        }
    }
}

/// The first bytes of a text file, as many as the snapshot has. To the scan
/// and the viewports a file that only grew is the file they started with.
struct SnapshotSource<'a> {
    source: &'a FileSource,
    snapshot: SourceFingerprint,
}

impl PositionedRead for SnapshotSource<'_> {
    fn size(&self) -> io::Result<u64> {
        self.fingerprint().map(SourceFingerprint::size)
    }

    fn fingerprint(&self) -> io::Result<SourceFingerprint> {
        let current = self.source.fingerprint()?;
        Ok(match self.snapshot.compare(current) {
            SourceChange::Grew => self.snapshot,
            _ => current,
        })
    }

    fn read_at(&self, offset: u64, destination: &mut [u8]) -> io::Result<usize> {
        let left = self.snapshot.size().saturating_sub(offset);
        let count = usize::try_from(left)
            .unwrap_or(usize::MAX)
            .min(destination.len());
        self.source.read_at(offset, &mut destination[..count])
    }
}

/// The hash of the first and the last bytes of the first `size` bytes.
fn growth_evidence(source: &FileSource, size: u64) -> io::Result<u64> {
    let reach = u64::try_from(GROWTH_EVIDENCE_BYTES).map_err(io::Error::other)?;
    let mut hash = Hash::default();
    let mut buffer = [0_u8; GROWTH_EVIDENCE_BYTES];
    for start in [0, size.saturating_sub(reach)] {
        let length = usize::try_from((size - start).min(reach)).map_err(io::Error::other)?;
        let mut filled = 0;
        while filled < length {
            let offset = start + u64::try_from(filled).map_err(io::Error::other)?;
            let count = source.read_at(offset, &mut buffer[filled..length])?;
            if count == 0 {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
            }
            filled += count;
        }
        hash = hash.with(&buffer[..length]);
    }
    Ok(hash.value())
}

/// The scan's index and, before the scan reaches it, the anchor.
struct IndexAndAnchor<'a> {
    index: &'a leanrows_core::AdaptiveRowIndex,
    anchor: Option<Checkpoint>,
}

impl CheckpointLookup for IndexAndAnchor<'_> {
    fn nearest_checkpoint(&self, row: u64) -> Checkpoint {
        let indexed = self.index.nearest_checkpoint(row);
        self.anchor
            .filter(|anchor| anchor.row() <= row && anchor.row() > indexed.row())
            .unwrap_or(indexed)
    }
}

impl DocumentEngine {
    /// Opens a regular local file read-only and materializes a bounded first
    /// viewport before any full-file indexing loop begins.
    #[cfg(test)]
    pub(crate) fn open(
        path: &Path,
        token: &CancellationToken,
        generation: CancellationGeneration,
    ) -> Result<OpenedDocument, DocumentEngineError> {
        Self::open_sheet(path, OpenChoices::default(), token, generation)
    }

    /// Opens a document with the reader's choices and default portable hooks.
    ///
    /// # Errors
    /// Returns [`DocumentEngineError`] when path validation, open, sampling,
    /// initial scan setup, or initial viewport construction fails.
    pub fn open_sheet(
        path: &Path,
        choices: OpenChoices,
        token: &CancellationToken,
        generation: CancellationGeneration,
    ) -> Result<OpenedDocument, DocumentEngineError> {
        Self::open_sheet_with_options(
            path,
            choices,
            CellEncoding::Utf16,
            portable_platform(),
            token,
            generation,
        )
    }

    /// Opens a document with explicit target cell encoding and platform hooks.
    ///
    /// # Errors
    /// Returns [`DocumentEngineError`] when path validation, open, sampling,
    /// initial scan setup, or initial viewport construction fails.
    pub fn open_sheet_with_options(
        path: &Path,
        choices: OpenChoices,
        cell_encoding: CellEncoding,
        platform: Arc<dyn PlatformHooks>,
        token: &CancellationToken,
        generation: CancellationGeneration,
    ) -> Result<OpenedDocument, DocumentEngineError> {
        let engine =
            Self::open_without_rows(path, choices, cell_encoding, platform, token, generation)?;
        let first_snapshot = engine.snapshot(0, token, generation)?;
        Ok(OpenedDocument {
            engine,
            first_snapshot,
        })
    }

    /// Opens a document and reads no rows yet, for a caller that chooses
    /// which rows to show first.
    ///
    /// # Errors
    /// Returns [`DocumentEngineError`] when path validation, open, sampling
    /// or initial scan setup fails.
    pub fn open_without_rows(
        path: &Path,
        choices: OpenChoices,
        cell_encoding: CellEncoding,
        platform: Arc<dyn PlatformHooks>,
        token: &CancellationToken,
        generation: CancellationGeneration,
    ) -> Result<Self, DocumentEngineError> {
        let kind = infer_format(path)?;
        let path = validate_local_regular_path_with(path, platform.as_ref())?;
        let access = DocumentAccess::of(kind);
        let file = open_source_file(&path, access).map_err(|source| DocumentEngineError::Io {
            operation: "open file read-only",
            source,
        })?;
        let metadata = file.metadata().map_err(|source| DocumentEngineError::Io {
            operation: "inspect opened file",
            source,
        })?;
        if !metadata.is_file() {
            return Err(DocumentEngineError::NotRegularFile);
        }
        if metadata_is_reparse(&metadata) {
            return Err(DocumentEngineError::ReparsePointUnsupported);
        }
        let handle_snapshot = platform
            .capture_handle_fingerprint(&file)
            .map_err(|source| DocumentEngineError::Io {
                operation: "capture opened file handle identity",
                source,
            })?;
        let source = FileSource::from_file(file).map_err(|source| DocumentEngineError::Io {
            operation: "capture opened file metadata",
            source,
        })?;
        let source_snapshot =
            SourceFingerprint::capture(&source).map_err(|source| DocumentEngineError::Io {
                operation: "capture opened file fingerprint",
                source,
            })?;
        let evidence = match access {
            DocumentAccess::Shared => growth_evidence(&source, source_snapshot.size()),
            DocumentAccess::NoWriters => Ok(0),
        }
        .map_err(|source| DocumentEngineError::Io {
            operation: "read the ends of the opened file",
            source,
        })?;
        let path_hash = Hash::of(path.as_os_str().as_encoded_bytes()).value();
        let (content, key) = match kind {
            DocumentKind::Text(format) => {
                let size = source_snapshot.size();
                open_text(&source, size, format, choices, path_hash)?
            }
            DocumentKind::Xlsx => {
                let xlsx = open_xlsx(&source, choices.sheet, token, generation)?;
                let key = FileKey::workbook(package_hash(&xlsx.workbook), path_hash);
                (DocumentContent::Xlsx(Box::new(xlsx)), key)
            }
        };
        if token.is_cancelled(generation) {
            return Err(DocumentEngineError::Cancelled);
        }
        let viewport_limits = viewport_limits()?;
        let projection_limits = FieldProjectionLimits::new(
            MAX_PROJECTED_FIELDS,
            MAX_DECODED_BYTES_PER_FIELD,
            MAX_DECODED_BYTES_PER_ROW,
        )?;
        Ok(Self {
            path,
            source,
            source_snapshot,
            handle_snapshot,
            platform,
            cell_encoding,
            content,
            viewport_limits,
            projection_limits,
            integrity_failed: Cell::new(false),
            bytes_since_strong_path_check: 0,
            choices,
            growth_evidence: evidence,
            proven_size: Cell::new(source_snapshot.size()),
            hidden: HiddenColumns::NONE,
            key,
            anchor: None,
        })
    }

    /// Whether the document shows rows that are written while it is open.
    #[must_use]
    pub const fn can_follow(&self) -> bool {
        matches!(self.content, DocumentContent::Text { .. })
    }

    /// Whether the file is no longer the one that was opened. Only opening
    /// it again helps.
    #[must_use]
    pub const fn source_failed(&self) -> bool {
        self.integrity_failed.get()
    }

    /// Looks whether a completely scanned text file has grown, and if so lets
    /// the scan go on with the new bytes.
    ///
    /// # Errors
    /// Returns [`DocumentEngineError`] when the file was rewritten, replaced,
    /// cut short or cannot be read.
    pub fn follow(&mut self) -> Result<SourceUpdate, DocumentEngineError> {
        if !self.can_follow() || !self.progress().is_complete() {
            return Ok(SourceUpdate::Unchanged);
        }
        self.verify_source(true)?;
        let read_error = |source| DocumentEngineError::Io {
            operation: "read the bytes added to the file",
            source,
        };
        let longer = SourceFingerprint::capture(&self.source).map_err(read_error)?;
        if self.source_snapshot.compare(longer) != SourceChange::Grew {
            return Ok(SourceUpdate::Unchanged);
        }
        let handle_snapshot = self
            .platform
            .capture_handle_fingerprint(self.source.as_file())
            .map_err(read_error)?;
        let evidence = growth_evidence(&self.source, longer.size()).map_err(read_error)?;
        let decided_early = usize::try_from(self.source_snapshot.size())
            .is_ok_and(|size| size < SEPARATOR_SAMPLE_BYTES);
        let DocumentContent::Text {
            format,
            separator,
            encoding,
            scan,
        } = &mut self.content
        else {
            return Ok(SourceUpdate::Unchanged);
        };
        if decided_early {
            let sample = read_sample(&self.source, longer.size(), SEPARATOR_SAMPLE_BYTES)?;
            let now = DocumentSeparator::decide(*format, self.choices.separator, Some(&sample));
            let encoding_now = DocumentEncoding::decide(self.choices.encoding, Some(&sample));
            if now.map(|now| now.separator) != separator.map(|then| then.separator)
                || encoding_now.encoding != encoding.encoding
            {
                return Ok(SourceUpdate::Reopen);
            }
            // The same answer may have better reasons now.
            *separator = now;
            *encoding = encoding_now;
        }
        scan.extend(longer)?;
        self.source_snapshot = longer;
        self.handle_snapshot = handle_snapshot;
        self.growth_evidence = evidence;
        self.proven_size.set(longer.size());
        Ok(SourceUpdate::Grew)
    }

    /// The text file as the scan and the viewports see it.
    const fn snapshot_source(&self) -> SnapshotSource<'_> {
        SnapshotSource {
            source: &self.source,
            snapshot: self.source_snapshot,
        }
    }

    /// What recognises this file when it opens again.
    #[must_use]
    pub const fn key(&self) -> &FileKey {
        &self.key
    }

    /// Shows another sheet of a workbook whose scan has not started. Returns
    /// whether the workbook offers it.
    ///
    /// # Errors
    /// Returns [`DocumentEngineError`] when the sheet cannot be read.
    pub fn choose_sheet(&mut self, sheet: usize) -> Result<bool, DocumentEngineError> {
        let DocumentContent::Xlsx(xlsx) = &mut self.content else {
            return Ok(false);
        };
        if !xlsx.sheets.iter().any(|choice| choice.index == sheet) {
            return Ok(false);
        }
        if xlsx.scan.sheet() != sheet {
            xlsx.scan =
                XlsxSheetScan::new(&self.source, &xlsx.workbook, sheet).map_err(map_xlsx_error)?;
        }
        Ok(true)
    }

    /// The nearest row start at or above `row` that needs no scan to find,
    /// and the evidence that finds it again; `None` without one after the
    /// first row, for a workbook, or when the file cannot be read.
    #[must_use]
    pub fn anchor_for(&self, row: u64) -> Option<(Checkpoint, u64)> {
        let DocumentContent::Text { scan, .. } = &self.content else {
            return None;
        };
        let anchor = IndexAndAnchor {
            index: scan.index(),
            anchor: self.anchor,
        }
        .nearest_checkpoint(row);
        (anchor.row() > 0).then_some(())?;
        Some((anchor, self.anchor_evidence(anchor)?))
    }

    /// Lets viewports start at `anchor` until the scan reaches it, when
    /// `evidence` says that the file still has a row there: the same bytes
    /// around it and the same separator. A file that only grew does. The
    /// scan checks the row's number later, in [`Self::check_anchor`].
    /// Returns whether the anchor is used.
    pub fn use_anchor(&mut self, anchor: Checkpoint, evidence: u64) -> bool {
        let known = anchor.row() > 0 && self.anchor_evidence(anchor) == Some(evidence);
        self.anchor = known.then_some(anchor);
        known
    }

    /// Whether rows from `row` on can be read without scanning up to them:
    /// the scan passed `row`, or an anchor is at or above it.
    #[must_use]
    pub fn reaches(&self, row: u64) -> bool {
        let progress = self.progress();
        progress.is_complete()
            || progress.row_count() > row
            || self.anchor.is_some_and(|anchor| anchor.row() <= row)
    }

    /// Whether the document holds a row start its own scan has not reached.
    #[must_use]
    pub const fn has_anchor(&self) -> bool {
        self.anchor.is_some()
    }

    /// Once the scan has passed the anchor, checks it against the scan and
    /// lets it go. Returns false when the scan found the row elsewhere, so
    /// rows shown from the anchor carry wrong numbers and must be read again.
    ///
    /// # Errors
    /// Returns [`DocumentEngineError`] when the row cannot be read.
    pub fn check_anchor(
        &mut self,
        token: &CancellationToken,
        generation: CancellationGeneration,
    ) -> Result<bool, DocumentEngineError> {
        let Some(anchor) = self.anchor else {
            return Ok(true);
        };
        let DocumentContent::Text {
            separator, scan, ..
        } = &self.content
        else {
            return Ok(true);
        };
        if scan.record_count() <= anchor.row() {
            if scan.is_complete() {
                self.anchor = None;
                return Ok(false);
            }
            return Ok(true);
        }
        let viewport = read_viewport(
            &self.snapshot_source(),
            DocumentSeparator::rules(*separator),
            scan.index(),
            anchor.row(),
            self.viewport_limits,
            token,
            generation,
        )
        .map_err(map_viewport_error)?;
        self.anchor = None;
        Ok(viewport
            .records()
            .first()
            .is_some_and(|record| record.span().start() == anchor.offset()))
    }

    fn anchor_evidence(&self, anchor: Checkpoint) -> Option<u64> {
        let DocumentContent::Text { separator, .. } = &self.content else {
            return None;
        };
        let size = self.source_snapshot.size();
        if anchor.offset() == 0 || anchor.offset() >= size {
            return None;
        }
        let reach = u64::try_from(ANCHOR_EVIDENCE_BYTES).ok()?;
        let start = anchor.offset().saturating_sub(reach);
        let end = anchor.offset().saturating_add(reach).min(size);
        let mut around = [0_u8; 2 * ANCHOR_EVIDENCE_BYTES];
        let around = around.get_mut(..usize::try_from(end - start).ok()?)?;
        let mut filled = 0;
        while filled < around.len() {
            let offset = start + u64::try_from(filled).ok()?;
            match self.source.read_at(offset, &mut around[filled..]) {
                Ok(count) if count > 0 => filled += count,
                _ => return None,
            }
        }
        let separator = separator.map_or(0, |separator| separator.separator.dialect().delimiter());
        Some(
            Hash::of(&[separator])
                .with_number(anchor.row())
                .with_number(anchor.offset())
                .with(around)
                .value(),
        )
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) const fn format(&self) -> DocumentKind {
        match &self.content {
            DocumentContent::Text { format, .. } => DocumentKind::Text(*format),
            DocumentContent::Xlsx(_) => DocumentKind::Xlsx,
        }
    }

    /// The separator a `.csv` or `.tsv` document is read with, and how it
    /// was decided.
    #[must_use]
    pub const fn separator(&self) -> Option<DocumentSeparator> {
        match &self.content {
            DocumentContent::Text { separator, .. } => *separator,
            DocumentContent::Xlsx(_) => None,
        }
    }

    /// The encoding a text document is read with, and how it was decided.
    #[must_use]
    pub const fn encoding(&self) -> Option<DocumentEncoding> {
        match &self.content {
            DocumentContent::Text { encoding, .. } => Some(*encoding),
            DocumentContent::Xlsx(_) => None,
        }
    }

    /// The visible worksheets of a workbook and the one shown, if any.
    #[must_use]
    pub fn sheets(&self) -> Option<(&[SheetChoice], usize)> {
        match &self.content {
            DocumentContent::Text { .. } => None,
            DocumentContent::Xlsx(xlsx) => Some((&xlsx.sheets, xlsx.scan.sheet())),
        }
    }

    /// Performs at most one fixed 64 KiB scan quantum.
    ///
    /// # Errors
    /// Returns [`DocumentEngineError`] on I/O, scan, or source-integrity failure.
    pub fn scan_step(
        &mut self,
        token: &CancellationToken,
        generation: CancellationGeneration,
    ) -> Result<DocumentScanStep, DocumentEngineError> {
        if token.is_cancelled(generation) {
            return Ok(DocumentScanStep {
                processed_bytes: 0,
                discovered_rows: 0,
                status: DocumentScanStatus::Cancelled,
                progress: self.progress(),
            });
        }
        self.verify_source(false)?;
        let (processed_bytes, discovered_rows, status) = match &mut self.content {
            DocumentContent::Text { scan, .. } => {
                let source = SnapshotSource {
                    source: &self.source,
                    snapshot: self.source_snapshot,
                };
                let step = match scan.step(&source, MAX_SCAN_STEP_BYTES, token, generation) {
                    Ok(step) => step,
                    Err(error) => {
                        if error.is_source_integrity_failure() {
                            self.integrity_failed.set(true);
                        }
                        return Err(DocumentEngineError::Scan(error));
                    }
                };
                (
                    step.processed_bytes(),
                    step.discovered_records(),
                    match step.status() {
                        ScanStepStatus::Progress => DocumentScanStatus::Progress,
                        ScanStepStatus::Complete => DocumentScanStatus::Complete,
                        ScanStepStatus::Cancelled => DocumentScanStatus::Cancelled,
                    },
                )
            }
            DocumentContent::Xlsx(xlsx) => {
                let step = xlsx
                    .scan
                    .step(&self.source, MAX_SCAN_STEP_BYTES, token, generation)
                    .map_err(map_xlsx_error)?;
                (
                    step.consumed_bytes(),
                    step.discovered_rows(),
                    match step.status() {
                        XlsxScanStatus::Progress => DocumentScanStatus::Progress,
                        XlsxScanStatus::Complete => DocumentScanStatus::Complete,
                        XlsxScanStatus::Cancelled => DocumentScanStatus::Cancelled,
                    },
                )
            }
        };
        self.bytes_since_strong_path_check = self
            .bytes_since_strong_path_check
            .saturating_add(u64::try_from(processed_bytes).unwrap_or(u64::MAX));
        let strong_path_check = self.bytes_since_strong_path_check >= STRONG_PATH_CHECK_BYTES
            || status == DocumentScanStatus::Complete;
        self.verify_source(strong_path_check)?;
        if strong_path_check {
            self.bytes_since_strong_path_check = 0;
        }
        Ok(DocumentScanStep {
            processed_bytes,
            discovered_rows,
            status,
            progress: self.progress(),
        })
    }

    #[must_use]
    pub fn progress(&self) -> DocumentProgress {
        match &self.content {
            DocumentContent::Text { scan, .. } => {
                let progress = scan.progress();
                DocumentProgress {
                    scanned_bytes: progress.scanned_bytes(),
                    source_bytes: progress.source_bytes(),
                    row_count: progress.record_count(),
                    complete: progress.is_complete(),
                    diagnostic: scan.diagnostic(),
                }
            }
            DocumentContent::Xlsx(xlsx) => {
                // Progress is the compressed sheet bytes read, out of the
                // file size; a complete scan reports the whole file.
                let progress = xlsx.scan.progress();
                let source_bytes = self.source_snapshot.size();
                DocumentProgress {
                    scanned_bytes: if progress.is_complete() {
                        source_bytes
                    } else {
                        progress.compressed_read().min(source_bytes)
                    },
                    source_bytes,
                    row_count: progress.rows(),
                    complete: progress.is_complete(),
                    diagnostic: None,
                }
            }
        }
    }

    /// Sets the data columns that later viewports leave empty. Their fields
    /// are still split from the record, so the columns after them keep their
    /// places, but their text is not decoded or encoded.
    pub fn set_hidden_columns(&mut self, hidden: HiddenColumns) {
        self.hidden = hidden;
    }

    /// Reconstructs and pre-encodes one bounded viewport.
    ///
    /// # Errors
    /// Returns [`DocumentEngineError`] if cancelled, source integrity changed, or reading fails.
    pub fn snapshot(
        &self,
        first_row: u64,
        token: &CancellationToken,
        generation: CancellationGeneration,
    ) -> Result<UiRowSnapshot, DocumentEngineError> {
        if token.is_cancelled(generation) {
            return Err(DocumentEngineError::Cancelled);
        }
        self.verify_source(true)?;
        let (rules, encoding, scan) = match &self.content {
            DocumentContent::Text {
                separator,
                encoding,
                scan,
                ..
            } => (
                DocumentSeparator::rules(*separator),
                encoding.encoding,
                scan,
            ),
            DocumentContent::Xlsx(xlsx) => {
                let snapshot = self.xlsx_snapshot(xlsx, first_row, token, generation)?;
                self.verify_source(true)?;
                return Ok(snapshot);
            }
        };
        let viewport = match read_viewport(
            &self.snapshot_source(),
            rules,
            &IndexAndAnchor {
                index: scan.index(),
                anchor: self.anchor,
            },
            first_row,
            self.viewport_limits,
            token,
            generation,
        ) {
            Ok(viewport) => viewport,
            Err(error) => {
                if matches!(
                    error,
                    ViewportError::SourceShrank | ViewportError::SourceChanged { .. }
                ) {
                    self.integrity_failed.set(true);
                }
                return Err(map_viewport_error(error));
            }
        };
        self.verify_source(true)?;
        let mut rows = Vec::new();
        rows.try_reserve_exact(viewport.records().len())
            .map_err(|_| DocumentEngineError::AllocationUnavailable)?;
        let column_kind = column_kind(rules);
        let mut data_columns = usize::from(column_kind == UiColumnKind::Preview);
        for record in viewport.records() {
            if token.is_cancelled(generation) {
                return Err(DocumentEngineError::Cancelled);
            }
            let row = build_cached_row(
                record,
                rules,
                encoding,
                self.projection_limits,
                self.hidden,
                self.cell_encoding,
            )?;
            data_columns = data_columns.max(row.data_columns());
            rows.push(row);
        }
        Ok(UiRowSnapshot {
            first_row,
            rows,
            columns: UiColumnLayout::new(column_kind, data_columns)?,
            reached_eof: viewport.reached_eof(),
            diagnostic: viewport.csv_diagnostic(),
            hidden: self.hidden,
        })
    }

    /// The workbook, the shown sheet and the retained handle, for a sort of
    /// the sheet on the document worker. `None` for text documents.
    #[must_use]
    pub const fn xlsx_sort_parts(&self) -> Option<(&FileSource, &XlsxWorkbook, usize)> {
        match &self.content {
            DocumentContent::Xlsx(xlsx) => Some((&self.source, &xlsx.workbook, xlsx.scan.sheet())),
            DocumentContent::Text { .. } => None,
        }
    }

    /// Clones the retained read-only handle for a literal-query session.
    ///
    /// The clone is proven against the current document snapshot before it is
    /// returned, and the returned source continues performing strong path and
    /// handle checks for the lifetime of the query.
    ///
    /// # Errors
    /// Returns [`DocumentEngineError`] when Find is unavailable (`.xlsx`), source
    /// integrity fails, or handle cloning fails.
    pub fn query_plan(&self) -> Result<DocumentQueryPlan, DocumentEngineError> {
        let rules = match &self.content {
            DocumentContent::Text { separator, .. } => DocumentSeparator::rules(*separator),
            DocumentContent::Xlsx(_) => return Err(DocumentEngineError::FindUnavailable),
        };
        self.verify_source(true)?;
        let file = self
            .source
            .as_file()
            .try_clone()
            .map_err(|source| DocumentEngineError::Io {
                operation: "clone retained file handle for query",
                source,
            })?;
        let source = FileSource::from_file(file).map_err(|source| DocumentEngineError::Io {
            operation: "inspect cloned query file handle",
            source,
        })?;
        let query_source = DocumentQuerySource {
            source,
            read_cache: RefCell::new(QueryReadCache::new()?),
            path: self.path.clone(),
            source_snapshot: self.source_snapshot,
            handle_snapshot: self.handle_snapshot,
            platform: Arc::clone(&self.platform),
            integrity_failed: Cell::new(false),
        };
        query_source
            .verify_strong_source()
            .map_err(|source| DocumentEngineError::Io {
                operation: "validate cloned query snapshot",
                source,
            })?;
        self.verify_source(true)?;
        Ok(DocumentQueryPlan {
            source: query_source,
            format: rules,
        })
    }

    fn xlsx_snapshot(
        &self,
        xlsx: &XlsxContent,
        first_row: u64,
        token: &CancellationToken,
        generation: CancellationGeneration,
    ) -> Result<UiRowSnapshot, DocumentEngineError> {
        let viewport = xlsx
            .scan
            .read_rows(
                &self.source,
                &xlsx.workbook,
                first_row,
                MAX_VIEWPORT_ROWS,
                XlsxRowLimits {
                    max_columns: MAX_PROJECTED_FIELDS,
                    max_cell_bytes: MAX_DECODED_BYTES_PER_FIELD,
                    max_row_bytes: MAX_DECODED_BYTES_PER_ROW,
                },
                token,
                generation,
            )
            .map_err(map_xlsx_error)?;
        let reached_eof = viewport.reached_end();
        let mut rows = Vec::new();
        rows.try_reserve_exact(viewport.rows().len())
            .map_err(|_| DocumentEngineError::AllocationUnavailable)?;
        let mut data_columns = 0;
        for row in viewport.into_rows() {
            if token.is_cancelled(generation) {
                return Err(DocumentEngineError::Cancelled);
            }
            let row = build_xlsx_row(&row, self.hidden, self.cell_encoding)?;
            data_columns = data_columns.max(row.data_columns());
            rows.push(row);
        }
        Ok(UiRowSnapshot {
            first_row,
            rows,
            columns: UiColumnLayout::new(UiColumnKind::Cells, data_columns)?,
            reached_eof,
            diagnostic: None,
            hidden: self.hidden,
        })
    }

    /// Revalidates the retained handle and selected path and materializes a sorted page.
    ///
    /// # Errors
    /// Returns [`DocumentEngineError`] if cancelled, source integrity fails, or reading fails.
    pub fn snapshot_ordered(
        &self,
        order: &leanrows_core::SortedOrder,
        first_row: u64,
        token: &CancellationToken,
        generation: CancellationGeneration,
    ) -> Result<UiRowSnapshot, DocumentEngineError> {
        let (rules, encoding, scan) = match &self.content {
            DocumentContent::Text {
                separator,
                encoding,
                scan,
                ..
            } => (
                DocumentSeparator::rules(*separator),
                encoding.encoding,
                scan,
            ),
            DocumentContent::Xlsx(_) => {
                return self.xlsx_snapshot_ordered(order, first_row, token, generation);
            }
        };
        self.verify_source(true)?;
        let count = usize::try_from(order.len().saturating_sub(first_row))
            .unwrap_or(usize::MAX)
            .min(MAX_VIEWPORT_ROWS);
        let mut rows = Vec::new();
        rows.try_reserve_exact(count)
            .map_err(|_| DocumentEngineError::AllocationUnavailable)?;
        let column_kind = column_kind(rules);
        let mut data_columns = usize::from(column_kind == UiColumnKind::Preview);
        for index in 0..count {
            let rank = first_row
                + u64::try_from(index).map_err(|_| DocumentEngineError::ArithmeticOverflow)?;
            let descriptor = order.record_at(rank).map_err(|e| DocumentEngineError::Io {
                operation: "read sorted order",
                source: io::Error::other(e),
            })?;
            let record = leanrows_core::RecordPreview::read_at(
                &self.snapshot_source(),
                descriptor.source_row,
                descriptor.span,
                MAX_RECORD_PREVIEW_BYTES,
                token,
                generation,
            )
            .map_err(map_viewport_error)?;
            let mut row = build_cached_row(
                &record,
                rules,
                encoding,
                self.projection_limits,
                self.hidden,
                self.cell_encoding,
            )?;
            row.display_rank = rank;
            data_columns = data_columns.max(row.data_columns());
            rows.push(row);
        }
        self.verify_source(true)?;
        Ok(UiRowSnapshot {
            first_row,
            rows,
            columns: UiColumnLayout::new(column_kind, data_columns)?,
            reached_eof: first_row.saturating_add(count as u64) >= order.len(),
            diagnostic: scan.diagnostic(),
            hidden: self.hidden,
        })
    }

    /// A page of a sorted worksheet: each rank's row is read back from the
    /// sort's row file, not from the workbook, and built as the unsorted
    /// view builds it, hidden columns included.
    fn xlsx_snapshot_ordered(
        &self,
        order: &leanrows_core::SortedOrder,
        first_row: u64,
        token: &CancellationToken,
        generation: CancellationGeneration,
    ) -> Result<UiRowSnapshot, DocumentEngineError> {
        self.verify_source(true)?;
        let count = usize::try_from(order.len().saturating_sub(first_row))
            .unwrap_or(usize::MAX)
            .min(MAX_VIEWPORT_ROWS);
        let mut rows = Vec::new();
        rows.try_reserve_exact(count)
            .map_err(|_| DocumentEngineError::AllocationUnavailable)?;
        let mut data_columns = 0;
        for index in 0..count {
            if token.is_cancelled(generation) {
                return Err(DocumentEngineError::Cancelled);
            }
            let rank = first_row
                + u64::try_from(index).map_err(|_| DocumentEngineError::ArithmeticOverflow)?;
            let source = order.xlsx_row(rank).map_err(|e| DocumentEngineError::Io {
                operation: "read sorted sheet row",
                source: io::Error::other(e),
            })?;
            let mut row = build_xlsx_row(&source, self.hidden, self.cell_encoding)?;
            row.display_rank = rank;
            data_columns = data_columns.max(row.data_columns());
            rows.push(row);
        }
        Ok(UiRowSnapshot {
            first_row,
            rows,
            columns: UiColumnLayout::new(UiColumnKind::Cells, data_columns)?,
            reached_eof: first_row.saturating_add(count as u64) >= order.len(),
            diagnostic: None,
            hidden: self.hidden,
        })
    }

    /// Revalidates the retained handle and selected path after one query work
    /// quantum, before any newly found match is published to the UI.
    ///
    /// # Errors
    /// Returns [`DocumentEngineError`] when source integrity is lost or revalidation fails.
    pub fn validate_query_snapshot(&self) -> Result<(), DocumentEngineError> {
        self.verify_source(true)
    }

    fn verify_source(&self, strong_path_check: bool) -> Result<(), DocumentEngineError> {
        if self.integrity_failed.get() {
            return Err(DocumentEngineError::SourceIntegrityLost);
        }

        let entry_metadata = match fs::symlink_metadata(&self.path) {
            Ok(metadata) => metadata,
            Err(source) => {
                self.integrity_failed.set(true);
                return Err(DocumentEngineError::Io {
                    operation: "revalidate source path entry",
                    source,
                });
            }
        };
        if !entry_metadata.is_file() || metadata_is_reparse(&entry_metadata) {
            return self.reject_change(SourceChange::IdentityChanged, entry_metadata.len());
        }

        if let Some(expected) = self.handle_snapshot {
            self.verify_handle_snapshot(expected, strong_path_check)?;
        }

        // Check path identity before handle revision so POSIX rename(2) ctime
        // updates on an unlinked inode never mask IdentityChanged.
        let path_fingerprint = match FileSource::fingerprint_path(&self.path) {
            Ok(fingerprint) => fingerprint,
            Err(source) => {
                self.integrity_failed.set(true);
                return Err(DocumentEngineError::Io {
                    operation: "revalidate source path fingerprint",
                    source,
                });
            }
        };
        self.reject_change(
            self.source_snapshot.compare(path_fingerprint),
            path_fingerprint.size(),
        )?;

        // The open file is looked at after the path, so it is at least as long
        // when both are one file. A shorter one is not the file at the path.
        let handle_fingerprint = match SourceFingerprint::capture(&self.source) {
            Ok(fingerprint) => fingerprint,
            Err(source) => {
                self.integrity_failed.set(true);
                return Err(DocumentEngineError::Io {
                    operation: "revalidate opened file fingerprint",
                    source,
                });
            }
        };
        if handle_fingerprint.size() < path_fingerprint.size() && self.can_follow() {
            return self.reject_change(SourceChange::IdentityChanged, path_fingerprint.size());
        }
        self.reject_change(
            self.source_snapshot.compare(handle_fingerprint),
            handle_fingerprint.size(),
        )?;

        Ok(())
    }

    fn verify_handle_snapshot(
        &self,
        expected: SourceFingerprint,
        strong_path_check: bool,
    ) -> Result<(), DocumentEngineError> {
        let handle_evidence = match self
            .platform
            .capture_handle_fingerprint(self.source.as_file())
        {
            Ok(evidence) => evidence,
            Err(source) => {
                self.integrity_failed.set(true);
                return Err(DocumentEngineError::Io {
                    operation: "revalidate opened file identity",
                    source,
                });
            }
        };
        let handle_change = match handle_evidence {
            Some(actual) => expected.compare(actual),
            None => SourceChange::EvidenceLost,
        };
        self.reject_change(
            handle_change,
            handle_evidence.map_or(self.source_snapshot.size(), SourceFingerprint::size),
        )?;
        if !strong_path_check {
            return Ok(());
        }

        let access = match self.content {
            DocumentContent::Text { .. } => DocumentAccess::Shared,
            DocumentContent::Xlsx(_) => DocumentAccess::NoWriters,
        };
        let path_file = match open_source_file(&self.path, access) {
            Ok(file) => file,
            Err(source) => {
                self.integrity_failed.set(true);
                return Err(DocumentEngineError::Io {
                    operation: "reopen source path for identity validation",
                    source,
                });
            }
        };
        let metadata = match path_file.metadata() {
            Ok(metadata) => metadata,
            Err(source) => {
                self.integrity_failed.set(true);
                return Err(DocumentEngineError::Io {
                    operation: "inspect reopened source path",
                    source,
                });
            }
        };
        if !metadata.is_file() || metadata_is_reparse(&metadata) {
            return self.reject_change(SourceChange::IdentityChanged, metadata.len());
        }
        let path_evidence = match self.platform.capture_handle_fingerprint(&path_file) {
            Ok(evidence) => evidence,
            Err(source) => {
                self.integrity_failed.set(true);
                return Err(DocumentEngineError::Io {
                    operation: "capture current path identity",
                    source,
                });
            }
        };
        let path_change = match path_evidence {
            Some(actual) => expected.compare(actual),
            None => SourceChange::EvidenceLost,
        };
        self.reject_change(
            path_change,
            path_evidence.map_or(metadata.len(), SourceFingerprint::size),
        )
    }

    fn reject_change(
        &self,
        change: SourceChange,
        actual_size: u64,
    ) -> Result<(), DocumentEngineError> {
        if !change.is_changed() {
            return Ok(());
        }
        let change = match change {
            SourceChange::Grew if self.can_follow() => {
                if actual_size == self.proven_size.get()
                    || growth_evidence(&self.source, self.source_snapshot.size())
                        .is_ok_and(|now| now == self.growth_evidence)
                {
                    self.proven_size.set(actual_size);
                    return Ok(());
                }
                SourceChange::RevisionChanged
            }
            change => change,
        };
        self.integrity_failed.set(true);
        Err(DocumentEngineError::SourceChanged {
            change,
            expected_size: self.source_snapshot.size(),
            actual_size,
        })
    }
}

/// Progress usable after every cooperative scan quantum.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DocumentProgress {
    scanned_bytes: u64,
    source_bytes: u64,
    row_count: u64,
    complete: bool,
    diagnostic: Option<CsvDiagnostic>,
}

impl DocumentProgress {
    #[must_use]
    pub const fn scanned_bytes(self) -> u64 {
        self.scanned_bytes
    }

    #[must_use]
    pub const fn source_bytes(self) -> u64 {
        self.source_bytes
    }

    #[must_use]
    pub const fn row_count(self) -> u64 {
        self.row_count
    }

    #[must_use]
    pub const fn is_complete(self) -> bool {
        self.complete
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) const fn diagnostic(self) -> Option<CsvDiagnostic> {
        self.diagnostic
    }
}

/// Why one bounded worker quantum returned.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DocumentScanStatus {
    Progress,
    Complete,
    Cancelled,
}

/// Scan evidence emitted after one bounded worker quantum.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DocumentScanStep {
    processed_bytes: usize,
    discovered_rows: u64,
    status: DocumentScanStatus,
    progress: DocumentProgress,
}

impl DocumentScanStep {
    #[must_use]
    pub const fn processed_bytes(self) -> usize {
        self.processed_bytes
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) const fn discovered_rows(self) -> u64 {
        self.discovered_rows
    }

    #[must_use]
    pub const fn status(self) -> DocumentScanStatus {
        self.status
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) const fn progress(self) -> DocumentProgress {
        self.progress
    }
}

/// Sorted, immutable rows encoded in the frontend's target text encoding.
#[derive(Debug, Eq, PartialEq)]
pub struct UiRowSnapshot {
    first_row: u64,
    rows: Vec<UiCachedRow>,
    columns: UiColumnLayout,
    reached_eof: bool,
    diagnostic: Option<CsvDiagnostic>,
    /// The data columns these rows left empty.
    hidden: HiddenColumns,
}

/// Semantic shape of the bounded native data columns (excluding `Row`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiColumnKind {
    Preview,
    Fields,
    /// Workbook cells, titled with the sheet's column letters.
    Cells,
}

/// Bounded column metadata transferred alongside every immutable viewport.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UiColumnLayout {
    kind: UiColumnKind,
    data_columns: u8,
}

impl UiColumnLayout {
    fn new(kind: UiColumnKind, data_columns: usize) -> Result<Self, DocumentEngineError> {
        if data_columns > MAX_PROJECTED_FIELDS
            || (kind == UiColumnKind::Preview && data_columns != 1)
        {
            return Err(DocumentEngineError::TooManyDisplayColumns);
        }
        Ok(Self {
            kind,
            data_columns: u8::try_from(data_columns)
                .map_err(|_| DocumentEngineError::TooManyDisplayColumns)?,
        })
    }

    #[must_use]
    pub const fn preview() -> Self {
        Self {
            kind: UiColumnKind::Preview,
            data_columns: 1,
        }
    }

    #[must_use]
    pub const fn fields(data_columns: u8) -> Option<Self> {
        if data_columns as usize > MAX_PROJECTED_FIELDS {
            None
        } else {
            Some(Self {
                kind: UiColumnKind::Fields,
                data_columns,
            })
        }
    }

    #[must_use]
    pub const fn is_valid(self) -> bool {
        self.data_columns as usize <= MAX_PROJECTED_FIELDS
            && (matches!(self.kind, UiColumnKind::Fields | UiColumnKind::Cells)
                || self.data_columns == 1)
    }

    #[must_use]
    pub const fn kind(self) -> UiColumnKind {
        self.kind
    }

    #[must_use]
    pub const fn data_columns(self) -> u8 {
        self.data_columns
    }

    #[must_use]
    pub fn grow(self, candidate: Self) -> Option<Self> {
        if !self.is_valid() || !candidate.is_valid() || self.kind != candidate.kind {
            return None;
        }
        Some(Self {
            kind: self.kind,
            data_columns: if self.data_columns > candidate.data_columns {
                self.data_columns
            } else {
                candidate.data_columns
            },
        })
    }
}

impl UiRowSnapshot {
    #[must_use]
    pub const fn first_row(&self) -> u64 {
        self.first_row
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    #[must_use]
    pub const fn columns(&self) -> UiColumnLayout {
        self.columns
    }

    /// The data columns these rows left empty because they were hidden.
    #[must_use]
    pub const fn hidden(&self) -> HiddenColumns {
        self.hidden
    }

    #[must_use]
    pub(crate) const fn reached_eof(&self) -> bool {
        self.reached_eof
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) const fn diagnostic(&self) -> Option<CsvDiagnostic> {
        self.diagnostic
    }

    /// Returns stable NUL-terminated UTF-16 storage when encoded as UTF-16.
    #[must_use]
    pub fn cell(&self, absolute_row: u64, subitem: usize) -> Option<&[u16]> {
        let index = self
            .rows
            .binary_search_by_key(&absolute_row, |row| row.display_rank)
            .ok()?;
        self.rows.get(index)?.cell(subitem)
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn row(&self, absolute_row: u64) -> Option<&UiCachedRow> {
        let index = self
            .rows
            .binary_search_by_key(&absolute_row, |row| row.display_rank)
            .ok()?;
        self.rows.get(index)
    }

    /// Transfers the already encoded rows to the worker cache bridge.
    #[must_use]
    pub fn into_rows(self) -> Vec<UiCachedRow> {
        self.rows
    }
}

/// One cached row and its source/display integrity flags.
#[derive(Debug, Eq, PartialEq)]
pub struct UiCachedRow {
    absolute_row: u64,
    display_rank: u64,
    cells: Vec<EncodedCell>,
    source_truncated: bool,
    display_truncated: bool,
    escaped_non_utf8: bool,
}

pub struct UiCachedRowParts {
    pub absolute_row: u64,
    pub display_rank: u64,
    pub cells: Vec<EncodedCell>,
    pub source_truncated: bool,
    pub display_truncated: bool,
    pub escaped_non_utf8: bool,
}

impl UiCachedRow {
    fn data_columns(&self) -> usize {
        self.cells.len().saturating_sub(1)
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) const fn absolute_row(&self) -> u64 {
        self.absolute_row
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) const fn source_truncated(&self) -> bool {
        self.source_truncated
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) const fn display_truncated(&self) -> bool {
        self.display_truncated
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) const fn escaped_non_utf8(&self) -> bool {
        self.escaped_non_utf8
    }

    #[must_use]
    fn cell(&self, subitem: usize) -> Option<&[u16]> {
        self.cells.get(subitem).and_then(EncodedCell::as_slice)
    }

    /// Moves encoded cell ownership without decoding or copying source text.
    #[must_use]
    pub fn into_parts(self) -> UiCachedRowParts {
        UiCachedRowParts {
            absolute_row: self.absolute_row,
            display_rank: self.display_rank,
            cells: self.cells,
            source_truncated: self.source_truncated,
            display_truncated: self.display_truncated,
            escaped_non_utf8: self.escaped_non_utf8,
        }
    }
}

/// One pre-encoded display cell awaiting transfer into [`crate::ImmutableRowCache`].
#[derive(Debug, Eq, PartialEq)]
pub enum EncodedCell {
    Utf16(Box<[u16]>),
    Utf8(Box<str>),
}

impl EncodedCell {
    fn decimal(value: u64, cell_encoding: CellEncoding) -> Result<Self, DocumentEngineError> {
        let mut digits = [0_u8; MAX_ROW_NUMBER_UTF16_UNITS];
        let mut cursor = digits.len();
        let mut remaining = value;
        loop {
            cursor -= 1;
            let digit = u8::try_from(remaining % 10)
                .map_err(|_| DocumentEngineError::ArithmeticOverflow)?;
            digits[cursor] = b'0' + digit;
            remaining /= 10;
            if remaining == 0 {
                break;
            }
        }
        let slice = &digits[cursor..];
        match cell_encoding {
            CellEncoding::Utf16 => {
                let mut units = Vec::new();
                units
                    .try_reserve_exact(slice.len() + 1)
                    .map_err(|_| DocumentEngineError::AllocationUnavailable)?;
                units.extend(slice.iter().copied().map(u16::from));
                units.push(0);
                Ok(Self::Utf16(units.into_boxed_slice()))
            }
            CellEncoding::Utf8 => {
                let mut text = String::new();
                text.try_reserve_exact(slice.len())
                    .map_err(|_| DocumentEngineError::AllocationUnavailable)?;
                for byte in slice {
                    text.push(char::from(*byte));
                }
                Ok(Self::Utf8(text.into_boxed_str()))
            }
        }
    }

    /// An empty cell, kept in a hidden column's place.
    fn empty(cell_encoding: CellEncoding) -> Result<Self, DocumentEngineError> {
        match cell_encoding {
            CellEncoding::Utf16 => {
                let mut units = Vec::new();
                units
                    .try_reserve_exact(1)
                    .map_err(|_| DocumentEngineError::AllocationUnavailable)?;
                units.push(0);
                Ok(Self::Utf16(units.into_boxed_slice()))
            }
            CellEncoding::Utf8 => Ok(Self::Utf8(Box::from(""))),
        }
    }

    #[must_use]
    fn as_slice(&self) -> Option<&[u16]> {
        match self {
            Self::Utf16(units) => Some(units),
            Self::Utf8(_) => None,
        }
    }

    /// Converts ownership into a [`crate::DisplayCell`] without copying the payload.
    #[must_use]
    pub fn into_display_cell(self) -> Option<crate::DisplayCell> {
        match self {
            Self::Utf16(units) => crate::DisplayCell::from_nul_terminated_utf16(units),
            Self::Utf8(utf8) => crate::DisplayCell::from_utf8(utf8),
        }
    }
}

enum PreviewBuffer {
    Utf16(Vec<u16>),
    Utf8(String),
}

struct PreviewBuilder {
    buffer: PreviewBuffer,
    limit: usize,
    truncated: bool,
    escaped_non_utf8: bool,
}

impl PreviewBuilder {
    fn new(
        limit: usize,
        input_bytes: usize,
        cell_encoding: CellEncoding,
    ) -> Result<Self, DocumentEngineError> {
        let maximum = limit
            .checked_add(1)
            .ok_or(DocumentEngineError::ArithmeticOverflow)?;
        // One input byte can expand to at most a six-unit visible control
        // escape. Reserve only the bounded amount this field can require.
        let capacity = input_bytes.saturating_mul(6).saturating_add(5).min(maximum);
        let buffer = match cell_encoding {
            CellEncoding::Utf16 => {
                let mut units = Vec::new();
                units
                    .try_reserve_exact(capacity)
                    .map_err(|_| DocumentEngineError::AllocationUnavailable)?;
                PreviewBuffer::Utf16(units)
            }
            CellEncoding::Utf8 => {
                let mut text = String::new();
                text.try_reserve_exact(capacity)
                    .map_err(|_| DocumentEngineError::AllocationUnavailable)?;
                PreviewBuffer::Utf8(text)
            }
        };
        Ok(Self {
            buffer,
            limit,
            truncated: false,
            escaped_non_utf8: false,
        })
    }

    /// Decodes `bytes` in `encoding` into the cell. This and the core's
    /// `TextEncoding::decode` are the one decode step for every cell: a byte
    /// that is not text shows as `\xNN`, and only such bytes count as
    /// escaped.
    fn push_bytes(&mut self, bytes: &[u8], encoding: TextEncoding) {
        for piece in encoding.decode(bytes) {
            match piece {
                Decoded::Text(text) => {
                    for character in text.chars() {
                        self.push_char(character);
                    }
                }
                Decoded::Char(character) => self.push_char(character),
                Decoded::Invalid(byte) => self.push_hex_byte(byte),
            }
        }
    }

    fn push_char(&mut self, character: char) {
        match character {
            '\n' => self.push_ascii(r"\n"),
            '\r' => self.push_ascii(r"\r"),
            '\t' => self.push_ascii(r"\t"),
            '\0' => self.push_ascii(r"\0"),
            value if value.is_control() => self.push_control_escape(value),
            value => match &mut self.buffer {
                PreviewBuffer::Utf16(units) => {
                    let mut encoded = [0_u16; 2];
                    let slice = value.encode_utf16(&mut encoded);
                    let available = self.limit.saturating_sub(units.len());
                    let retained = available.min(slice.len());
                    units.extend_from_slice(&slice[..retained]);
                    if retained != slice.len() {
                        self.truncated = true;
                    }
                }
                PreviewBuffer::Utf8(text) => {
                    let needed = value.len_utf8();
                    if text.len().saturating_add(needed) <= self.limit {
                        text.push(value);
                    } else {
                        self.truncated = true;
                    }
                }
            },
        }
    }

    fn push_control_escape(&mut self, character: char) {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        self.push_ascii(r"\u{");
        let mut digits = [0_u8; 6];
        let mut cursor = digits.len();
        let mut remaining = u32::from(character);
        loop {
            cursor -= 1;
            let index = usize::try_from(remaining & 0x0f).unwrap_or_default();
            digits[cursor] = HEX[index];
            remaining >>= 4;
            if remaining == 0 {
                break;
            }
        }
        self.push_ascii_bytes(&digits[cursor..]);
        self.push_ascii("}");
    }

    fn push_hex_byte(&mut self, byte: u8) {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        self.escaped_non_utf8 = true;
        let encoded = [
            b'\\',
            b'x',
            HEX[usize::from(byte >> 4)],
            HEX[usize::from(byte & 0x0f)],
        ];
        self.push_ascii_bytes(&encoded);
    }

    fn push_ascii(&mut self, text: &str) {
        self.push_ascii_bytes(text.as_bytes());
    }

    fn push_ascii_bytes(&mut self, bytes: &[u8]) {
        match &mut self.buffer {
            PreviewBuffer::Utf16(units) => {
                let available = self.limit.saturating_sub(units.len());
                let retained = available.min(bytes.len());
                units.extend(bytes[..retained].iter().copied().map(u16::from));
                if retained != bytes.len() {
                    self.truncated = true;
                }
            }
            PreviewBuffer::Utf8(text) => {
                let available = self.limit.saturating_sub(text.len());
                let retained = available.min(bytes.len());
                for byte in &bytes[..retained] {
                    text.push(char::from(*byte));
                }
                if retained != bytes.len() {
                    self.truncated = true;
                }
            }
        }
    }

    fn finish(self, omission_marker: bool) -> EncodedCell {
        match self.buffer {
            PreviewBuffer::Utf16(mut units) => {
                if omission_marker || self.truncated {
                    const MARKER: &[u16] = &[32, 46, 46, 46];
                    if self.limit >= MARKER.len() {
                        units.truncate(self.limit - MARKER.len());
                        units.extend_from_slice(MARKER);
                    }
                }
                units.push(0);
                EncodedCell::Utf16(units.into_boxed_slice())
            }
            PreviewBuffer::Utf8(mut text) => {
                if omission_marker || self.truncated {
                    const MARKER: &str = " ...";
                    if self.limit >= MARKER.len() {
                        let mut cut = (self.limit - MARKER.len()).min(text.len());
                        while cut > 0 && !text.is_char_boundary(cut) {
                            cut -= 1;
                        }
                        text.truncate(cut);
                        text.push_str(MARKER);
                    }
                }
                EncodedCell::Utf8(text.into_boxed_str())
            }
        }
    }
}

/// Delimited documents show field columns, line documents one preview.
const fn column_kind(rules: ViewportFormat) -> UiColumnKind {
    match rules {
        ViewportFormat::Delimited(_) => UiColumnKind::Fields,
        ViewportFormat::Lines => UiColumnKind::Preview,
    }
}

fn build_cached_row(
    record: &RecordPreview,
    rules: ViewportFormat,
    encoding: TextEncoding,
    projection_limits: FieldProjectionLimits,
    hidden: HiddenColumns,
    cell_encoding: CellEncoding,
) -> Result<UiCachedRow, DocumentEngineError> {
    let mut source_truncated = record.is_truncated();
    let mut display_truncated = false;
    let mut escaped_non_utf8 = false;
    let mut cells = Vec::new();
    if let ViewportFormat::Delimited(dialect) = rules {
        let projection = project_delimited_record(record, dialect, projection_limits)?;
        source_truncated |= projection.are_fields_truncated();
        cells
            .try_reserve_exact(projection.fields().len().saturating_add(1))
            .map_err(|_| DocumentEngineError::AllocationUnavailable)?;
        cells.push(EncodedCell::decimal(
            record.row().saturating_add(1),
            cell_encoding,
        )?);
        for (index, field) in projection.fields().iter().enumerate() {
            if hidden.contains(index + 1) {
                cells.push(EncodedCell::empty(cell_encoding)?);
                continue;
            }
            let mut value = PreviewBuilder::new(
                MAX_PREVIEW_UTF16_UNITS,
                field.decoded_bytes().len(),
                cell_encoding,
            )?;
            value.push_bytes(field.decoded_bytes(), encoding);
            source_truncated |= field.is_truncated();
            display_truncated |= value.truncated;
            escaped_non_utf8 |= value.escaped_non_utf8;
            cells.push(value.finish(field.is_truncated()));
        }
    } else {
        cells
            .try_reserve_exact(2)
            .map_err(|_| DocumentEngineError::AllocationUnavailable)?;
        cells.push(EncodedCell::decimal(
            record.row().saturating_add(1),
            cell_encoding,
        )?);
        let mut preview =
            PreviewBuilder::new(MAX_PREVIEW_UTF16_UNITS, record.bytes().len(), cell_encoding)?;
        preview.push_bytes(record.bytes(), encoding);
        escaped_non_utf8 |= preview.escaped_non_utf8;
        display_truncated = preview.truncated;
        cells.push(preview.finish(source_truncated));
    }
    Ok(UiCachedRow {
        absolute_row: record.row(),
        display_rank: record.row(),
        cells,
        source_truncated,
        display_truncated,
        escaped_non_utf8,
    })
}

fn build_xlsx_row(
    row: &XlsxRow,
    hidden: HiddenColumns,
    cell_encoding: CellEncoding,
) -> Result<UiCachedRow, DocumentEngineError> {
    let mut source_truncated = row.is_truncated();
    let mut display_truncated = false;
    let mut escaped_non_utf8 = false;
    let mut cells = Vec::new();
    cells
        .try_reserve_exact(row.cells().len().saturating_add(1))
        .map_err(|_| DocumentEngineError::AllocationUnavailable)?;
    cells.push(EncodedCell::decimal(
        row.index().saturating_add(1),
        cell_encoding,
    )?);
    for (index, cell) in row.cells().iter().enumerate() {
        if hidden.contains(index + 1) {
            cells.push(EncodedCell::empty(cell_encoding)?);
            continue;
        }
        let mut value =
            PreviewBuilder::new(MAX_PREVIEW_UTF16_UNITS, cell.bytes().len(), cell_encoding)?;
        // Workbook text is UTF-8: XML that is not UTF-8 is refused.
        value.push_bytes(cell.bytes(), TextEncoding::Utf8);
        source_truncated |= cell.is_truncated();
        display_truncated |= value.truncated;
        escaped_non_utf8 |= value.escaped_non_utf8;
        cells.push(value.finish(cell.is_truncated()));
    }
    Ok(UiCachedRow {
        absolute_row: row.index(),
        display_rank: row.index(),
        cells,
        source_truncated,
        display_truncated,
        escaped_non_utf8,
    })
}

/// Decides how a text file is read, from one read of its first bytes, on the
/// document worker and before the scan starts. The sample is freed before the
/// scan session allocates its own read buffer.
fn open_text(
    source: &FileSource,
    size: u64,
    format: DocumentFormat,
    choices: OpenChoices,
    path_hash: u64,
) -> Result<(DocumentContent, FileKey), DocumentEngineError> {
    let decides = choices.encoding.is_none()
        || (format == DocumentFormat::Csv && choices.separator.is_none());
    // With nothing to decide, only the file's key needs its first bytes.
    let limit = if decides {
        SEPARATOR_SAMPLE_BYTES
    } else {
        HEAD_BYTES
    };
    let sample = read_sample(source, size, limit)?;
    let key = FileKey::text(&sample.bytes, path_hash);
    let sample = decides.then_some(sample);
    let encoding = DocumentEncoding::decide(choices.encoding, sample.as_ref());
    let separator = DocumentSeparator::decide(format, choices.separator, sample.as_ref());
    drop(sample);
    let scan = ScanSession::new(
        source,
        DocumentSeparator::rules(separator),
        ScanSessionConfig::new(
            INDEX_CAPACITY,
            INITIAL_ROW_STRIDE,
            READ_BUFFER_BYTES,
            CANCELLATION_CHECK_BYTES,
        ),
    )?;
    let content = DocumentContent::Text {
        format,
        separator,
        encoding,
        scan,
    };
    Ok((content, key))
}

/// What a workbook holds, from its ZIP directory: the name, checksum and
/// size of each part.
fn package_hash(workbook: &XlsxWorkbook) -> u64 {
    workbook
        .parts()
        .fold(Hash::default(), |hash, (name, crc32, bytes)| {
            hash.with(name.as_bytes())
                .with_number(u64::from(crc32))
                .with_number(bytes)
        })
        .value()
}

fn open_xlsx(
    source: &FileSource,
    sheet: Option<usize>,
    token: &CancellationToken,
    generation: CancellationGeneration,
) -> Result<XlsxContent, DocumentEngineError> {
    let workbook = XlsxWorkbook::open(source, XlsxLimits::standard(), token, generation)
        .map_err(map_xlsx_error)?;
    let mut sheets = Vec::new();
    for (index, candidate) in workbook.sheets().iter().enumerate() {
        if candidate.is_offered() {
            sheets
                .try_reserve(1)
                .map_err(|_| DocumentEngineError::AllocationUnavailable)?;
            sheets.push(SheetChoice {
                index,
                name: candidate.name().to_owned(),
            });
        }
    }
    let index = match sheet {
        Some(index) if sheets.iter().any(|choice| choice.index == index) => index,
        Some(_) => return Err(DocumentEngineError::Xlsx(XlsxError::SheetOutOfRange)),
        None => workbook
            .default_sheet()
            .ok_or(DocumentEngineError::Xlsx(XlsxError::NoWorksheet))?,
    };
    let scan = XlsxSheetScan::new(source, &workbook, index).map_err(map_xlsx_error)?;
    Ok(XlsxContent {
        workbook,
        scan,
        sheets,
    })
}

fn map_xlsx_error(error: XlsxError) -> DocumentEngineError {
    match error {
        XlsxError::Cancelled => DocumentEngineError::Cancelled,
        other => DocumentEngineError::Xlsx(other),
    }
}

fn viewport_limits() -> Result<EngineLimits, DocumentEngineError> {
    let budget = ManagedMemoryBudget::new(
        CORE_OPERATION_BUDGET_BYTES,
        READ_BUFFER_BYTES,
        MAX_VIEWPORT_PAYLOAD_BYTES,
        CHECKPOINT_BUDGET_BYTES,
        VIEWPORT_SCRATCH_BYTES,
    )?;
    Ok(EngineLimits::new(
        READ_BUFFER_BYTES,
        MAX_VIEWPORT_ROWS,
        MAX_RECORD_PREVIEW_BYTES,
        MAX_VIEWPORT_PAYLOAD_BYTES,
        CANCELLATION_CHECK_BYTES,
        budget,
    )?)
}

pub(crate) fn infer_format(path: &Path) -> Result<DocumentKind, DocumentEngineError> {
    let extension = path
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .ok_or(DocumentEngineError::UnsupportedFormat)?;
    if extension.eq_ignore_ascii_case("csv") {
        Ok(DocumentKind::Text(DocumentFormat::Csv))
    } else if extension.eq_ignore_ascii_case("tsv") {
        Ok(DocumentKind::Text(DocumentFormat::Tsv))
    } else if extension.eq_ignore_ascii_case("jsonl") || extension.eq_ignore_ascii_case("ndjson") {
        Ok(DocumentKind::Text(DocumentFormat::Jsonl))
    } else if extension.eq_ignore_ascii_case("log") || extension.eq_ignore_ascii_case("txt") {
        Ok(DocumentKind::Text(DocumentFormat::Log))
    } else if extension.eq_ignore_ascii_case("xlsx") {
        Ok(DocumentKind::Xlsx)
    } else {
        Err(DocumentEngineError::UnsupportedFormat)
    }
}

#[cfg(windows)]
fn open_source_file(path: &Path, access: DocumentAccess) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;

    const FILE_SHARE_READ: u32 = 0x0000_0001;
    const FILE_SHARE_WRITE: u32 = 0x0000_0002;
    const FILE_SHARE_DELETE: u32 = 0x0000_0004;

    // FILE_SHARE_WRITE lets a program go on writing to a text file that is
    // open here, and lets one open here that is being written. Without it no
    // in-place writer can change a workbook under the retained snapshot.
    // FILE_SHARE_DELETE is always there, so that editors can replace the file
    // when they save; the path identity checks then notice the new one.
    let writers = match access {
        DocumentAccess::Shared => FILE_SHARE_WRITE,
        DocumentAccess::NoWriters => 0,
    };
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE | writers)
        .open(path)
}

#[cfg(not(windows))]
fn open_source_file(path: &Path, _access: DocumentAccess) -> io::Result<File> {
    File::open(path)
}

#[cfg(windows)]
fn metadata_is_reparse(metadata: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;

    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn metadata_is_reparse(metadata: &Metadata) -> bool {
    metadata.file_type().is_symlink()
}

#[cfg(test)]
fn validate_local_regular_path(path: &Path) -> Result<PathBuf, DocumentEngineError> {
    validate_local_regular_path_with(path, portable_platform().as_ref())
}

fn validate_local_regular_path_with(
    path: &Path,
    platform: &dyn PlatformHooks,
) -> Result<PathBuf, DocumentEngineError> {
    if path.as_os_str().is_empty() {
        return Err(DocumentEngineError::EmptyPath);
    }
    if path.as_os_str().len() > MAX_PATH_STORAGE_BYTES {
        return Err(DocumentEngineError::PathTooLong);
    }
    validate_path_syntax(path)?;
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|source| DocumentEngineError::Io {
                operation: "resolve current directory",
                source,
            })?
            .join(path)
    };
    platform.ensure_local_volume(&absolute)?;
    let entry_metadata =
        fs::symlink_metadata(&absolute).map_err(|source| DocumentEngineError::Io {
            operation: "inspect selected path entry",
            source,
        })?;
    if metadata_is_reparse(&entry_metadata) {
        return Err(DocumentEngineError::ReparsePointUnsupported);
    }
    let canonical = fs::canonicalize(&absolute).map_err(|source| DocumentEngineError::Io {
        operation: "resolve file path",
        source,
    })?;
    validate_path_syntax(&canonical)?;
    platform.ensure_local_volume(&canonical)?;
    let metadata = fs::symlink_metadata(&canonical).map_err(|source| DocumentEngineError::Io {
        operation: "inspect file path",
        source,
    })?;
    if !metadata.is_file() {
        return Err(DocumentEngineError::NotRegularFile);
    }
    if metadata_is_reparse(&metadata) {
        return Err(DocumentEngineError::ReparsePointUnsupported);
    }
    Ok(canonical)
}

#[cfg(windows)]
fn validate_path_syntax(path: &Path) -> Result<(), DocumentEngineError> {
    use std::path::{Component, Prefix};

    let prefix = match path.components().next() {
        Some(Component::Prefix(prefix)) => Some(prefix.kind()),
        _ => None,
    };
    match prefix {
        Some(Prefix::UNC(_, _) | Prefix::VerbatimUNC(_, _)) => {
            Err(DocumentEngineError::RemotePathUnsupported)
        }
        Some(Prefix::DeviceNS(_) | Prefix::Verbatim(_)) => {
            Err(DocumentEngineError::UnsupportedPathSyntax)
        }
        _ if path.to_string_lossy().starts_with("//") => {
            Err(DocumentEngineError::RemotePathUnsupported)
        }
        _ => Ok(()),
    }
}

#[cfg(not(windows))]
fn validate_path_syntax(path: &Path) -> Result<(), DocumentEngineError> {
    let path = path.to_string_lossy();
    if path.starts_with(r"\\") || path.starts_with("//") {
        Err(DocumentEngineError::RemotePathUnsupported)
    } else {
        Ok(())
    }
}

fn map_viewport_error(error: ViewportError) -> DocumentEngineError {
    match error {
        ViewportError::Cancelled => DocumentEngineError::Cancelled,
        other => DocumentEngineError::Viewport(other),
    }
}

/// A fail-closed document open, scan, projection, or cache-build failure.
#[derive(Debug)]
pub enum DocumentEngineError {
    EmptyPath,
    PathTooLong,
    RemotePathUnsupported,
    UnsupportedPathSyntax,
    UnsupportedVolume,
    VolumeQueryFailed,
    UnsupportedFormat,
    NotRegularFile,
    ReparsePointUnsupported,
    SourceChanged {
        change: SourceChange,
        expected_size: u64,
        actual_size: u64,
    },
    SourceIntegrityLost,
    Cancelled,
    AllocationUnavailable,
    ArithmeticOverflow,
    TooManyDisplayColumns,
    Io {
        operation: &'static str,
        source: io::Error,
    },
    Budget(BudgetError),
    Scan(ScanSessionError),
    Viewport(ViewportError),
    Projection(FieldProjectionError),
    Xlsx(XlsxError),
    FindUnavailable,
}

impl From<BudgetError> for DocumentEngineError {
    fn from(error: BudgetError) -> Self {
        Self::Budget(error)
    }
}

impl From<ScanSessionError> for DocumentEngineError {
    fn from(error: ScanSessionError) -> Self {
        Self::Scan(error)
    }
}

impl From<FieldProjectionError> for DocumentEngineError {
    fn from(error: FieldProjectionError) -> Self {
        Self::Projection(error)
    }
}

impl fmt::Display for DocumentEngineError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyPath => {
                formatter.write_str(crate::localization::english().error_path_required)
            }
            Self::PathTooLong => {
                formatter.write_str(crate::localization::english().error_path_too_long)
            }
            Self::RemotePathUnsupported => {
                formatter.write_str(crate::localization::english().error_remote_path)
            }
            Self::UnsupportedPathSyntax => {
                formatter.write_str(crate::localization::english().error_device_path)
            }
            Self::UnsupportedVolume => {
                formatter.write_str(crate::localization::english().error_volume)
            }
            Self::VolumeQueryFailed => {
                formatter.write_str(crate::localization::english().error_volume_check)
            }
            Self::UnsupportedFormat => {
                formatter.write_str(crate::localization::english().error_format)
            }
            Self::NotRegularFile => {
                formatter.write_str(crate::localization::english().error_not_file)
            }
            Self::ReparsePointUnsupported => {
                formatter.write_str(crate::localization::english().error_link)
            }
            Self::SourceChanged {
                change,
                expected_size,
                actual_size,
            } => formatter.write_str(&crate::localization::fill(
                crate::localization::english().error_changed,
                &[
                    ("change", &format!("{change:?}")),
                    ("expected", expected_size),
                    ("actual", actual_size),
                ],
            )),
            Self::SourceIntegrityLost => {
                formatter.write_str(crate::localization::english().error_untrusted)
            }
            Self::Cancelled => formatter.write_str(crate::localization::english().error_cancelled),
            Self::AllocationUnavailable => {
                formatter.write_str("bounded document cache allocation is unavailable")
            }
            Self::ArithmeticOverflow => formatter.write_str("document cache arithmetic overflowed"),
            Self::TooManyDisplayColumns => {
                formatter.write_str("document column metadata exceeded its fixed bound")
            }
            Self::Io { operation, source } => write!(formatter, "{operation}: {source}"),
            Self::Budget(error) => write!(formatter, "document memory plan failed: {error}"),
            Self::Scan(error) => write!(formatter, "document scan failed: {error}"),
            Self::Viewport(error) => write!(formatter, "document viewport failed: {error}"),
            Self::Projection(error) => write!(formatter, "row projection failed: {error}"),
            Self::Xlsx(error) => write!(formatter, "workbook: {error}"),
            Self::FindUnavailable => {
                formatter.write_str(crate::localization::english().error_find_xlsx)
            }
        }
    }
}

impl std::error::Error for DocumentEngineError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Budget(error) => Some(error),
            Self::Scan(error) => Some(error),
            Self::Viewport(error) => Some(error),
            Self::Projection(error) => Some(error),
            Self::Xlsx(error) => Some(error),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, OpenOptions};
    use std::io::{self, Write};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    use leanrows_core::{
        CancellationToken, DocumentFormat, Separator, TextEncoding, ViewportFormat,
    };

    use super::{
        DocumentEncoding, DocumentEngine, DocumentEngineError, DocumentKind, DocumentScanStatus,
        DocumentSeparator, EncodingOrigin, MAX_PREVIEW_UTF16_UNITS, OpenChoices, SeparatorOrigin,
        UiColumnKind, UiRowSnapshot, infer_format, validate_local_regular_path,
        validate_path_syntax,
    };

    static FIXTURE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

    struct TempFixture {
        path: PathBuf,
        directory: bool,
    }

    impl TempFixture {
        fn file(extension: &str, bytes: &[u8]) -> io::Result<Self> {
            let path = unique_path(extension);
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?;
            file.write_all(bytes)?;
            Ok(Self {
                path,
                directory: false,
            })
        }

        fn directory(extension: &str) -> io::Result<Self> {
            let path = unique_path(extension);
            fs::create_dir(&path)?;
            Ok(Self {
                path,
                directory: true,
            })
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempFixture {
        fn drop(&mut self) {
            if self.directory {
                let _ = fs::remove_dir(&self.path);
            } else {
                let _ = fs::remove_file(&self.path);
            }
        }
    }

    fn unique_path(extension: &str) -> PathBuf {
        let sequence = FIXTURE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "leanrows-document-engine-{}-{sequence}.{extension}",
            std::process::id()
        ))
    }

    fn open(fixture: &TempFixture) -> Result<(DocumentEngine, UiRowSnapshot), DocumentEngineError> {
        let token = CancellationToken::new();
        DocumentEngine::open(fixture.path(), &token, token.snapshot())
            .map(super::OpenedDocument::into_parts)
    }

    fn cell_text(
        snapshot: &UiRowSnapshot,
        row: u64,
        subitem: usize,
    ) -> Result<String, Box<dyn std::error::Error>> {
        let units = snapshot.cell(row, subitem).ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "expected cached cell is missing")
        })?;
        let payload = units.strip_suffix(&[0]).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "cached cell is not NUL terminated",
            )
        })?;
        Ok(String::from_utf16(payload)?)
    }

    #[test]
    fn format_inference_is_explicit_and_case_insensitive() {
        let cases = [
            ("rows.csv", DocumentFormat::Csv),
            ("rows.CSV", DocumentFormat::Csv),
            ("rows.tsv", DocumentFormat::Tsv),
            ("rows.jsonl", DocumentFormat::Jsonl),
            ("rows.NDJSON", DocumentFormat::Jsonl),
            ("rows.log", DocumentFormat::Log),
            ("rows.TXT", DocumentFormat::Log),
        ];
        for (path, expected) in cases {
            assert_eq!(
                infer_format(Path::new(path)).ok(),
                Some(DocumentKind::Text(expected))
            );
        }
        assert_eq!(
            infer_format(Path::new("book.XLSX")).ok(),
            Some(DocumentKind::Xlsx)
        );
        for unsupported in ["book.xlsm", "book.xlsb", "book.xls"] {
            assert!(matches!(
                infer_format(Path::new(unsupported)),
                Err(DocumentEngineError::UnsupportedFormat)
            ));
        }
        assert!(matches!(
            infer_format(Path::new("rows.parquet")),
            Err(DocumentEngineError::UnsupportedFormat)
        ));
        assert!(matches!(
            infer_format(Path::new("rows")),
            Err(DocumentEngineError::UnsupportedFormat)
        ));
    }

    #[test]
    fn quoted_csv_newlines_and_escaped_quotes_are_projected()
    -> Result<(), Box<dyn std::error::Error>> {
        let fixture = TempFixture::file(
            "csv",
            b"name,notes\nalpha,\"line1\nline2\"\nbeta,\"say \"\"hi\"\"\"\n",
        )?;
        let (engine, first) = open(&fixture)?;
        assert_eq!(engine.format(), DocumentKind::Text(DocumentFormat::Csv));
        assert_eq!(engine.progress().scanned_bytes(), 0);
        assert_eq!(engine.progress().row_count(), 0);
        assert_eq!(first.len(), 3);
        assert!(first.reached_eof());
        assert_eq!(first.columns().kind(), UiColumnKind::Fields);
        assert_eq!(first.columns().data_columns(), 2);
        assert_eq!(cell_text(&first, 0, 0)?, "1");
        assert_eq!(cell_text(&first, 0, 1)?, "name");
        assert_eq!(cell_text(&first, 0, 2)?, "notes");
        assert_eq!(cell_text(&first, 1, 1)?, "alpha");
        assert_eq!(cell_text(&first, 1, 2)?, r"line1\nline2");
        assert_eq!(cell_text(&first, 2, 1)?, "beta");
        assert_eq!(cell_text(&first, 2, 2)?, "say \"hi\"");
        Ok(())
    }

    #[test]
    fn tsv_jsonl_ndjson_log_and_txt_use_expected_display_rules()
    -> Result<(), Box<dyn std::error::Error>> {
        let tsv = TempFixture::file("tsv", b"a\tb\n")?;
        let (engine, first) = open(&tsv)?;
        assert_eq!(engine.format(), DocumentKind::Text(DocumentFormat::Tsv));
        assert_eq!(first.columns().kind(), UiColumnKind::Fields);
        assert_eq!(first.columns().data_columns(), 2);
        assert_eq!(cell_text(&first, 0, 1)?, "a");
        assert_eq!(cell_text(&first, 0, 2)?, "b");

        let cases: [(&str, &[u8], DocumentFormat, &str); 4] = [
            ("jsonl", b"{\"a\":1}\n", DocumentFormat::Jsonl, "{\"a\":1}"),
            ("ndjson", b"{\"b\":2}\n", DocumentFormat::Jsonl, "{\"b\":2}"),
            ("log", b"INFO\tready\n", DocumentFormat::Log, r"INFO\tready"),
            ("txt", b"plain text\n", DocumentFormat::Log, "plain text"),
        ];
        for (extension, bytes, expected_format, expected_preview) in cases {
            let fixture = TempFixture::file(extension, bytes)?;
            let (engine, first) = open(&fixture)?;
            assert_eq!(engine.format(), DocumentKind::Text(expected_format));
            assert_eq!(first.columns().kind(), UiColumnKind::Preview);
            assert_eq!(first.columns().data_columns(), 1);
            assert_eq!(cell_text(&first, 0, 1)?, expected_preview);
        }
        Ok(())
    }

    #[test]
    fn csv_empty_trailing_quoted_escaped_and_multiline_fields_remain_independent()
    -> Result<(), Box<dyn std::error::Error>> {
        let fixture = TempFixture::file(
            "csv",
            b",alpha,,\"a,b\",\"line1\nline2\",\"say \"\"hi\"\"\",\n",
        )?;
        let (_engine, first) = open(&fixture)?;
        assert_eq!(first.columns().kind(), UiColumnKind::Fields);
        assert_eq!(first.columns().data_columns(), 7);
        let expected = ["", "alpha", "", "a,b", r"line1\nline2", "say \"hi\"", ""];
        for (field, expected) in expected.into_iter().enumerate() {
            assert_eq!(cell_text(&first, 0, field.saturating_add(1))?, expected);
        }
        assert!(first.cell(0, 8).is_none());
        Ok(())
    }

    #[test]
    fn csv_field_count_is_capped_at_sixty_four_and_reports_source_truncation()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut line = (1..=65)
            .map(|field| format!("field-{field}"))
            .collect::<Vec<_>>()
            .join(",");
        line.push('\n');
        let fixture = TempFixture::file("csv", line.as_bytes())?;
        let (_engine, first) = open(&fixture)?;
        assert_eq!(first.columns().kind(), UiColumnKind::Fields);
        assert_eq!(first.columns().data_columns(), 64);
        assert_eq!(cell_text(&first, 0, 1)?, "field-1");
        assert_eq!(cell_text(&first, 0, 64)?, "field-64");
        assert!(first.cell(0, 65).is_none());
        let row = first
            .row(0)
            .ok_or_else(|| io::Error::other("bounded CSV row is missing"))?;
        assert!(row.source_truncated());
        Ok(())
    }

    fn open_with(
        fixture: &TempFixture,
        separator: Separator,
    ) -> Result<(DocumentEngine, UiRowSnapshot), DocumentEngineError> {
        let token = CancellationToken::new();
        let choices = OpenChoices {
            separator: Some(separator),
            ..OpenChoices::default()
        };
        DocumentEngine::open_sheet(fixture.path(), choices, &token, token.snapshot())
            .map(super::OpenedDocument::into_parts)
    }

    fn open_choices(
        fixture: &TempFixture,
        choices: OpenChoices,
    ) -> Result<(DocumentEngine, UiRowSnapshot), DocumentEngineError> {
        let token = CancellationToken::new();
        DocumentEngine::open_sheet(fixture.path(), choices, &token, token.snapshot())
            .map(super::OpenedDocument::into_parts)
    }

    const fn read_as(encoding: TextEncoding, origin: EncodingOrigin) -> DocumentEncoding {
        DocumentEncoding { encoding, origin }
    }

    fn scan_to_end(engine: &mut DocumentEngine) -> Result<u64, DocumentEngineError> {
        let token = CancellationToken::new();
        while engine.scan_step(&token, token.snapshot())?.status() != DocumentScanStatus::Complete {
        }
        Ok(engine.progress().row_count())
    }

    fn row_text(
        snapshot: &UiRowSnapshot,
        row: u64,
    ) -> Result<Vec<String>, Box<dyn std::error::Error>> {
        (1..=usize::from(snapshot.columns().data_columns()))
            .filter(|subitem| snapshot.cell(row, *subitem).is_some())
            .map(|subitem| cell_text(snapshot, row, subitem))
            .collect()
    }

    const fn csv_separator(separator: Separator, origin: SeparatorOrigin) -> DocumentSeparator {
        DocumentSeparator {
            separator,
            origin,
            extension_default: Separator::Comma,
        }
    }

    /// Display, hidden columns, Find and sort all read a detected semicolon
    /// file with the one semicolon dialect: decimal commas stay in their
    /// fields, and a quoted line break after a semicolon stays in its record.
    #[test]
    fn a_semicolon_csv_is_read_with_one_semicolon_dialect() -> Result<(), Box<dyn std::error::Error>>
    {
        let fixture = TempFixture::file(
            "csv",
            b"name;price;note\napple;1,50;\"a;b\"\npear;2,25;\"two\nlines\"\n",
        )?;
        let (mut engine, first) = open(&fixture)?;
        assert_eq!(
            engine.separator(),
            Some(csv_separator(Separator::Semicolon, SeparatorOrigin::Sample))
        );
        assert_eq!(first.columns().kind(), UiColumnKind::Fields);
        assert_eq!(first.columns().data_columns(), 3);
        assert_eq!(row_text(&first, 0)?, ["name", "price", "note"]);
        assert_eq!(row_text(&first, 1)?, ["apple", "1,50", "a;b"]);
        assert_eq!(row_text(&first, 2)?, ["pear", "2,25", r"two\nlines"]);
        assert_eq!(scan_to_end(&mut engine)?, 3);

        let semicolon = ViewportFormat::Delimited(Separator::Semicolon.dialect());
        assert_eq!(engine.query_plan()?.into_parts().1, semicolon);

        let mut hidden = crate::columns::HiddenColumns::NONE;
        assert!(hidden.hide(2, 3));
        engine.set_hidden_columns(hidden);
        let token = CancellationToken::new();
        let rows = engine.snapshot(0, &token, token.snapshot())?;
        assert_eq!(row_text(&rows, 1)?, ["apple", "", "a;b"]);
        Ok(())
    }

    #[test]
    fn a_sep_line_decides_the_separator_and_stays_a_row() -> Result<(), Box<dyn std::error::Error>>
    {
        let fixture = TempFixture::file("csv", b"sep=|\nname|city\nalice|paris,fr\n")?;
        let (mut engine, first) = open(&fixture)?;
        assert_eq!(
            engine.separator(),
            Some(csv_separator(Separator::Pipe, SeparatorOrigin::SepLine))
        );
        assert_eq!(row_text(&first, 0)?, ["sep=", ""]);
        assert_eq!(row_text(&first, 1)?, ["name", "city"]);
        assert_eq!(row_text(&first, 2)?, ["alice", "paris,fr"]);
        assert_eq!(scan_to_end(&mut engine)?, 3);
        Ok(())
    }

    #[test]
    fn a_chosen_separator_replaces_the_detected_one() -> Result<(), Box<dyn std::error::Error>> {
        let semicolon = TempFixture::file("csv", b"a;b;c\n1;2;3\n")?;
        let (engine, first) = open_with(&semicolon, Separator::Comma)?;
        assert_eq!(
            engine.separator(),
            Some(csv_separator(Separator::Comma, SeparatorOrigin::Chosen))
        );
        assert_eq!(first.columns().data_columns(), 1);
        assert_eq!(row_text(&first, 0)?, ["a;b;c"]);
        let (engine, first) = open_with(&semicolon, Separator::Pipe)?;
        assert_eq!(
            engine.separator().map(|chosen| chosen.separator),
            Some(Separator::Pipe)
        );
        assert_eq!(row_text(&first, 1)?, ["1;2;3"]);

        // A tab file can be read with another separator too.
        let tsv = TempFixture::file("tsv", b"a|b\tc\n")?;
        let (engine, first) = open_with(&tsv, Separator::Pipe)?;
        assert_eq!(
            engine.separator(),
            Some(DocumentSeparator {
                separator: Separator::Pipe,
                origin: SeparatorOrigin::Chosen,
                extension_default: Separator::Tab,
            })
        );
        assert_eq!(row_text(&first, 0)?, ["a", r"b\tc"]);

        // Line formats have no separator, and ignore a choice.
        let log = TempFixture::file("log", b"a;b\n")?;
        let (engine, first) = open_with(&log, Separator::Semicolon)?;
        assert_eq!(engine.separator(), None);
        assert_eq!(first.columns().kind(), UiColumnKind::Preview);
        assert_eq!(cell_text(&first, 0, 1)?, "a;b");
        Ok(())
    }

    #[test]
    fn tsv_keeps_tab_and_an_undecided_csv_keeps_comma() -> Result<(), Box<dyn std::error::Error>> {
        let tsv = TempFixture::file("tsv", b"a;b\tc\n")?;
        let (engine, _) = open(&tsv)?;
        assert_eq!(
            engine.separator(),
            Some(DocumentSeparator {
                separator: Separator::Tab,
                origin: SeparatorOrigin::Extension,
                extension_default: Separator::Tab,
            })
        );
        let one_column = TempFixture::file("csv", b"name\nalice\n")?;
        let (engine, _) = open(&one_column)?;
        assert_eq!(
            engine.separator(),
            Some(csv_separator(Separator::Comma, SeparatorOrigin::Extension))
        );
        let comma = TempFixture::file("csv", b"a,b\nc,d\n")?;
        let (engine, _) = open(&comma)?;
        assert_eq!(
            engine.separator(),
            Some(csv_separator(Separator::Comma, SeparatorOrigin::Sample))
        );
        Ok(())
    }

    /// On `main` the mark showed as U+FEFF at the start of the first cell,
    /// the quote after it did not open, so "a,b" split in two, and the quoted
    /// line break started a new row.
    #[test]
    fn a_byte_order_mark_is_not_shown_and_a_quote_after_it_opens()
    -> Result<(), Box<dyn std::error::Error>> {
        let fixture = TempFixture::file(
            "csv",
            b"\xEF\xBB\xBF\"a,b\",c\n\"line1\nline2\",x\nlast,row\n",
        )?;
        let (mut engine, first) = open(&fixture)?;
        assert_eq!(first.columns().data_columns(), 2);
        assert_eq!(row_text(&first, 0)?, ["a,b", "c"]);
        assert_eq!(row_text(&first, 1)?, [r"line1\nline2", "x"]);
        assert_eq!(row_text(&first, 2)?, ["last", "row"]);
        assert_eq!(scan_to_end(&mut engine)?, 3);

        let log = TempFixture::file("log", b"\xEF\xBB\xBFfirst line\nsecond\n")?;
        let (_, first) = open(&log)?;
        assert_eq!(cell_text(&first, 0, 1)?, "first line");

        let semicolon = TempFixture::file("csv", b"\xEF\xBB\xBF\"x;y\";z\n1;2\n")?;
        let (_, first) = open(&semicolon)?;
        assert_eq!(row_text(&first, 0)?, ["x;y", "z"]);

        let only_mark = TempFixture::file("csv", b"\xEF\xBB\xBF")?;
        let (mut engine, first) = open(&only_mark)?;
        assert!(first.is_empty());
        assert_eq!(scan_to_end(&mut engine)?, 0);
        Ok(())
    }

    /// A file whose first bytes are not UTF-8 and hold no UTF-8 character is
    /// read as Windows-1252, decoded once for its cells: the five bytes the
    /// encoding does not define show as `\xNN`, and only they count as
    /// escaped.
    #[test]
    fn a_windows_1252_file_is_decoded_for_its_cells() -> Result<(), Box<dyn std::error::Error>> {
        let fixture = TempFixture::file(
            "csv",
            b"name;city\nRen\xE9;Z\xFCrich\n\x93q\x94;\x80 5\nodd;\x81\n",
        )?;
        let (engine, first) = open(&fixture)?;
        assert_eq!(
            engine.encoding(),
            Some(read_as(TextEncoding::Windows1252, EncodingOrigin::Sample))
        );
        assert_eq!(
            engine.separator().map(|chosen| chosen.separator),
            Some(Separator::Semicolon)
        );
        assert_eq!(row_text(&first, 1)?, ["Ren\u{e9}", "Z\u{fc}rich"]);
        assert_eq!(row_text(&first, 2)?, ["\u{201c}q\u{201d}", "\u{20ac} 5"]);
        assert_eq!(row_text(&first, 3)?, ["odd", r"\x81"]);
        let decoded = first.row(1).ok_or("row 1 is missing")?;
        assert!(!decoded.escaped_non_utf8());
        let undefined = first.row(3).ok_or("row 3 is missing")?;
        assert!(undefined.escaped_non_utf8());

        let log = TempFixture::file("log", b"caf\xE9 au lait\n")?;
        let (engine, first) = open(&log)?;
        assert_eq!(
            engine.encoding(),
            Some(read_as(TextEncoding::Windows1252, EncodingOrigin::Sample))
        );
        assert_eq!(cell_text(&first, 0, 1)?, "caf\u{e9} au lait");
        Ok(())
    }

    #[test]
    fn utf8_stays_the_default_and_a_chosen_encoding_replaces_detection()
    -> Result<(), Box<dyn std::error::Error>> {
        // A mostly UTF-8 file with one bad byte stays UTF-8 and shows it.
        let mostly = TempFixture::file("csv", b"caf\xC3\xA9,ok\nbad\xFF,x\n")?;
        let (engine, first) = open(&mostly)?;
        assert_eq!(
            engine.encoding(),
            Some(read_as(TextEncoding::Utf8, EncodingOrigin::Default))
        );
        assert_eq!(row_text(&first, 0)?, ["caf\u{e9}", "ok"]);
        assert_eq!(row_text(&first, 1)?, [r"bad\xFF", "x"]);

        let windows = TempFixture::file("csv", b"Ren\xE9,Z\xFCrich\n")?;
        let utf8 = OpenChoices {
            encoding: Some(TextEncoding::Utf8),
            ..OpenChoices::default()
        };
        let (engine, first) = open_choices(&windows, utf8)?;
        assert_eq!(
            engine.encoding(),
            Some(read_as(TextEncoding::Utf8, EncodingOrigin::Chosen))
        );
        assert_eq!(row_text(&first, 0)?, [r"Ren\xE9", r"Z\xFCrich"]);

        let cp1252 = OpenChoices {
            encoding: Some(TextEncoding::Windows1252),
            ..OpenChoices::default()
        };
        let (engine, first) = open_choices(&mostly, cp1252)?;
        assert_eq!(
            engine.encoding(),
            Some(read_as(TextEncoding::Windows1252, EncodingOrigin::Chosen))
        );
        assert_eq!(row_text(&first, 0)?, ["caf\u{c3}\u{a9}", "ok"]);

        let (workbook, _) = open_xlsx("libreoffice-document-smoke.xlsx", None)?;
        assert_eq!(workbook.encoding(), None);
        Ok(())
    }

    /// The UTF-8 character keeps the file UTF-8; a file whose only
    /// non-ASCII bytes are not UTF-8 is read as Windows-1252.
    #[test]
    fn invalid_utf8_is_rendered_as_exact_visible_byte_escapes()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut bytes = "good caf\u{e9}\nbad".as_bytes().to_vec();
        bytes.push(0xff);
        bytes.extend_from_slice(b"tail\n");
        let fixture = TempFixture::file("log", &bytes)?;
        let (_engine, first) = open(&fixture)?;
        assert_eq!(cell_text(&first, 1, 1)?, r"bad\xFFtail");
        let row = first.row(1).ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "invalid UTF-8 row was not cached")
        })?;
        assert_eq!(row.absolute_row(), 1);
        assert!(row.escaped_non_utf8());
        assert!(!row.source_truncated());
        assert!(!row.display_truncated());
        Ok(())
    }

    #[test]
    fn stale_cancellation_generations_stop_open_scan_and_viewport_work()
    -> Result<(), Box<dyn std::error::Error>> {
        let fixture = TempFixture::file("log", b"one\ntwo\n")?;
        let stale_open_token = CancellationToken::new();
        let stale_open_generation = stale_open_token.snapshot();
        stale_open_token.cancel();
        assert!(matches!(
            DocumentEngine::open(fixture.path(), &stale_open_token, stale_open_generation),
            Err(DocumentEngineError::Cancelled)
        ));

        let token = CancellationToken::new();
        let opened = DocumentEngine::open(fixture.path(), &token, token.snapshot())?;
        let (mut engine, _first) = opened.into_parts();
        let stale = token.snapshot();
        token.cancel();
        let step = engine.scan_step(&token, stale)?;
        assert_eq!(step.status(), DocumentScanStatus::Cancelled);
        assert_eq!(step.processed_bytes(), 0);
        assert_eq!(step.discovered_rows(), 0);
        assert_eq!(step.progress().scanned_bytes(), 0);
        assert!(matches!(
            engine.snapshot(0, &token, stale),
            Err(DocumentEngineError::Cancelled)
        ));

        let current = token.snapshot();
        let resumed = engine.scan_step(&token, current)?;
        assert_eq!(resumed.status(), DocumentScanStatus::Complete);
        assert_eq!(resumed.progress().row_count(), 2);
        Ok(())
    }

    #[test]
    fn giant_record_preview_and_utf16_cache_stay_bounded() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut bytes = vec![b'x'; 2 * 1_024 * 1_024];
        bytes.push(b'\n');
        let fixture = TempFixture::file("log", &bytes)?;
        let (engine, first) = open(&fixture)?;
        assert_eq!(engine.progress().scanned_bytes(), 0);
        assert_eq!(first.len(), 1);
        assert!(first.reached_eof());
        let cell = first.cell(0, 1).ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "giant-record preview is missing")
        })?;
        assert!(cell.len() <= MAX_PREVIEW_UTF16_UNITS + 1);
        assert!(cell_text(&first, 0, 1)?.ends_with(" ..."));
        let row = first.row(0).ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "giant-record row is missing")
        })?;
        assert!(row.source_truncated());
        assert!(row.display_truncated());
        Ok(())
    }

    #[test]
    fn cooperative_scan_steps_are_capped_and_reach_exact_row_count()
    -> Result<(), Box<dyn std::error::Error>> {
        let bytes = b"row\n".repeat(20_000);
        let fixture = TempFixture::file("txt", &bytes)?;
        let token = CancellationToken::new();
        let opened = DocumentEngine::open(fixture.path(), &token, token.snapshot())?;
        let (mut engine, first) = opened.into_parts();
        assert_eq!(first.first_row(), 0);
        assert!(!first.is_empty());
        assert!(!first.reached_eof());
        assert_eq!(first.diagnostic(), None);

        let mut calls = 0_u32;
        let mut discovered = 0_u64;
        loop {
            let step = engine.scan_step(&token, token.snapshot())?;
            calls = calls.saturating_add(1);
            discovered = discovered.saturating_add(step.discovered_rows());
            assert!(step.processed_bytes() <= super::MAX_SCAN_STEP_BYTES);
            if step.status() == DocumentScanStatus::Complete {
                break;
            }
            assert_eq!(step.status(), DocumentScanStatus::Progress);
            assert!(calls < 100);
        }
        let progress = engine.progress();
        assert!(calls >= 2);
        assert_eq!(discovered, 20_000);
        assert_eq!(progress.row_count(), 20_000);
        assert_eq!(progress.scanned_bytes(), progress.source_bytes());
        assert!(progress.is_complete());
        assert_eq!(progress.diagnostic(), None);
        Ok(())
    }

    #[test]
    fn path_validation_fails_closed_without_touching_unc_paths()
    -> Result<(), Box<dyn std::error::Error>> {
        assert!(matches!(
            validate_local_regular_path(Path::new("")),
            Err(DocumentEngineError::EmptyPath)
        ));
        assert!(matches!(
            validate_path_syntax(Path::new(r"\\server\share\rows.csv")),
            Err(DocumentEngineError::RemotePathUnsupported)
        ));
        assert!(matches!(
            validate_path_syntax(Path::new("//server/share/rows.csv")),
            Err(DocumentEngineError::RemotePathUnsupported)
        ));

        let directory = TempFixture::directory("csv")?;
        assert!(matches!(
            validate_local_regular_path(directory.path()),
            Err(DocumentEngineError::NotRegularFile)
        ));

        let missing = unique_path("csv");
        assert!(matches!(
            validate_local_regular_path(&missing),
            Err(DocumentEngineError::Io { .. })
        ));

        let unsupported = TempFixture::file("bin", b"data")?;
        let token = CancellationToken::new();
        assert!(matches!(
            DocumentEngine::open(unsupported.path(), &token, token.snapshot()),
            Err(DocumentEngineError::UnsupportedFormat)
        ));
        Ok(())
    }

    fn xlsx_fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/xlsx")
            .join(name)
    }

    fn open_xlsx(
        name: &str,
        sheet: Option<usize>,
    ) -> Result<(DocumentEngine, UiRowSnapshot), DocumentEngineError> {
        let token = CancellationToken::new();
        let choices = OpenChoices {
            sheet,
            ..OpenChoices::default()
        };
        DocumentEngine::open_sheet(&xlsx_fixture(name), choices, &token, token.snapshot())
            .map(super::OpenedDocument::into_parts)
    }

    #[test]
    fn xlsx_opens_the_first_visible_sheet_as_lettered_cells()
    -> Result<(), Box<dyn std::error::Error>> {
        let (mut engine, first) = open_xlsx("openpyxl-features.xlsx", None)?;
        assert_eq!(engine.format(), DocumentKind::Xlsx);
        let (choices, current) = engine.sheets().ok_or("no sheet list")?;
        let names: Vec<&str> = choices.iter().map(|choice| choice.name.as_str()).collect();
        assert_eq!(names, ["Types", "Sparse", "Second visible"]);
        assert_eq!(current, 1);
        assert_eq!(first.columns().kind(), UiColumnKind::Cells);
        assert_eq!(first.columns().data_columns(), 2);
        assert_eq!(first.len(), 26);
        assert!(first.reached_eof());
        assert_eq!(cell_text(&first, 0, 0)?, "1");
        assert_eq!(cell_text(&first, 0, 1)?, "kind");
        assert_eq!(cell_text(&first, 7, 2)?, "2024-02-29");
        assert_eq!(cell_text(&first, 16, 2)?, r"line1\nline2\ttab  two spaces ");

        let token = CancellationToken::new();
        loop {
            let step = engine.scan_step(&token, token.snapshot())?;
            assert!(step.processed_bytes() <= super::MAX_SCAN_STEP_BYTES + 16 * 1_024);
            if step.status() == DocumentScanStatus::Complete {
                break;
            }
        }
        let progress = engine.progress();
        assert_eq!(progress.row_count(), 26);
        assert!(progress.is_complete());
        assert_eq!(progress.scanned_bytes(), progress.source_bytes());
        Ok(())
    }

    #[test]
    fn xlsx_sheets_are_chosen_by_workbook_index_and_hidden_ones_are_refused()
    -> Result<(), Box<dyn std::error::Error>> {
        let (engine, first) = open_xlsx("openpyxl-features.xlsx", Some(3))?;
        assert_eq!(engine.sheets().map(|(_, current)| current), Some(3));
        assert_eq!(cell_text(&first, 0, 1)?, "second visible sheet");
        for hidden in [0, 4, 9] {
            assert!(matches!(
                open_xlsx("openpyxl-features.xlsx", Some(hidden)),
                Err(DocumentEngineError::Xlsx(
                    leanrows_core::XlsxError::SheetOutOfRange
                ))
            ));
        }
        Ok(())
    }

    /// The CSV smoke fixture and `LibreOffice`'s conversion of it hold the same
    /// fields: alpha, "quoted, value", a two-line field, and (CSV only) an
    /// empty fourth field. Hiding the quoted field must leave its neighbours
    /// in their own columns, in both formats.
    #[test]
    fn hidden_fields_are_left_empty_in_csv_and_xlsx_rows() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut hidden = crate::columns::HiddenColumns::NONE;
        assert!(hidden.hide(2, 3));
        let token = CancellationToken::new();

        let csv = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/document-smoke.csv");
        let (mut engine, first) =
            DocumentEngine::open(&csv, &token, token.snapshot())?.into_parts();
        assert!(first.hidden().is_empty());
        assert_eq!(cell_text(&first, 0, 2)?, "quoted, value");
        engine.set_hidden_columns(hidden);
        let rows = engine.snapshot(0, &token, token.snapshot())?;
        assert_eq!(rows.hidden(), hidden);
        assert_eq!(rows.columns().data_columns(), 4);
        assert_eq!(cell_text(&rows, 0, 0)?, "1");
        assert_eq!(cell_text(&rows, 0, 1)?, "alpha");
        assert_eq!(cell_text(&rows, 0, 2)?, "");
        assert_eq!(cell_text(&rows, 0, 3)?, r"line1\nline2");
        assert_eq!(cell_text(&rows, 0, 4)?, "");

        let (mut workbook, cells) = open_xlsx("libreoffice-document-smoke.xlsx", None)?;
        assert_eq!(cell_text(&cells, 0, 2)?, "quoted, value");
        workbook.set_hidden_columns(hidden);
        let cells = workbook.snapshot(0, &token, token.snapshot())?;
        assert_eq!(cells.hidden(), hidden);
        assert_eq!(cells.columns().data_columns(), 3);
        assert_eq!(cell_text(&cells, 0, 1)?, "alpha");
        assert_eq!(cell_text(&cells, 0, 2)?, "");
        assert_eq!(cell_text(&cells, 0, 3)?, r"line1\nline2");

        workbook.set_hidden_columns(crate::columns::HiddenColumns::NONE);
        let shown = workbook.snapshot(0, &token, token.snapshot())?;
        assert!(shown.hidden().is_empty());
        assert_eq!(cell_text(&shown, 0, 2)?, "quoted, value");
        Ok(())
    }

    /// Sorts the shown sheet with the session the worker uses and returns
    /// the first three sorted rows as row number and cells A and B.
    fn sorted_xlsx_rows(
        engine: &DocumentEngine,
        request: leanrows_core::SortRequest,
    ) -> Result<Vec<Vec<String>>, String> {
        use leanrows_core::{
            SortConfig, SortPhase, SortResources, ViewportFormat, XlsxSortSession,
        };
        let (source, workbook, sheet) = engine
            .xlsx_sort_parts()
            .ok_or_else(|| "the workbook offers nothing to sort".to_owned())?;
        let folder = TempFixture::directory("sort").map_err(|e| e.to_string())?;
        let token = CancellationToken::new();
        let mut session = XlsxSortSession::new(
            source,
            workbook,
            sheet,
            SortConfig {
                format: ViewportFormat::Lines,
                encoding: leanrows_core::TextEncoding::Utf8,
                request,
                batch_capacity: 8192,
                merge_fan_in: 64,
                step_bytes: 64 * 1024,
            },
            SortResources::new(16 * 1024 * 1024, 1 << 30),
            folder.path(),
        )
        .map_err(|e| e.to_string())?;
        while session
            .advance(source, workbook, &token, token.snapshot())
            .map_err(|e| e.to_string())?
            .phase
            != SortPhase::Complete
        {}
        let order = session.into_order().map_err(|e| e.to_string())?;
        let page = engine
            .snapshot_ordered(&order, 0, &token, token.snapshot())
            .map_err(|e| e.to_string())?;
        (0..3)
            .map(|row| {
                (0..3)
                    .map(|column| cell_text(&page, row, column).map_err(|e| e.to_string()))
                    .collect()
            })
            .collect()
    }

    #[test]
    fn xlsx_sorted_pages_show_sheet_rows_and_keep_hidden_columns_empty()
    -> Result<(), Box<dyn std::error::Error>> {
        let (mut engine, _) = open_xlsx("openpyxl-features.xlsx", None)?;
        let request = leanrows_core::SortRequest {
            column: 1,
            mode: leanrows_core::SortMode::Text,
            direction: leanrows_core::SortDirection::Ascending,
        };
        // Column B of `Types` in text order starts with the empty cell of
        // row 16, then `#DIV/0!` (row 15) and `-1` (row 24).
        let rows = |values: [[&str; 3]; 3]| -> Result<Vec<Vec<String>>, String> {
            Ok(values
                .iter()
                .map(|row| row.iter().map(|text| (*text).to_owned()).collect())
                .collect())
        };
        assert_eq!(
            sorted_xlsx_rows(&engine, request),
            rows([
                ["16", "formula without cached value", ""],
                ["15", "error", "#DIV/0!"],
                ["24", "negative serial", "-1"],
            ])
        );
        let mut hidden = crate::columns::HiddenColumns::NONE;
        assert!(hidden.hide(1, 2));
        engine.set_hidden_columns(hidden);
        assert_eq!(
            sorted_xlsx_rows(&engine, request),
            rows([["16", "", ""], ["15", "", "#DIV/0!"], ["24", "", "-1"]])
        );
        Ok(())
    }

    #[test]
    fn xlsx_find_is_refused_and_hostile_workbooks_fail_closed()
    -> Result<(), Box<dyn std::error::Error>> {
        let (engine, _) = open_xlsx("libreoffice-document-smoke.xlsx", None)?;
        assert!(matches!(
            engine.query_plan(),
            Err(DocumentEngineError::FindUnavailable)
        ));
        assert!(matches!(
            open_xlsx("hostile-bomb-ratio.xlsx", None),
            Err(DocumentEngineError::Xlsx(
                leanrows_core::XlsxError::CompressionRatio { .. }
            ))
        ));
        assert!(matches!(
            open_xlsx("hostile-truncated.xlsx", None),
            Err(DocumentEngineError::Xlsx(
                leanrows_core::XlsxError::Truncated
            ))
        ));
        assert!(matches!(
            open_xlsx("hostile-doctype-xxe.xlsx", None),
            Err(DocumentEngineError::Xlsx(
                leanrows_core::XlsxError::Doctype { .. }
            ))
        ));
        Ok(())
    }

    #[cfg(windows)]
    fn require_write_sharing_violation(
        result: io::Result<std::fs::File>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        match result {
            Err(error) if error.raw_os_error() == Some(32) => Ok(()),
            Err(error) => Err(format!("expected Windows sharing violation, got {error}").into()),
            Ok(file) => {
                drop(file);
                Err("in-place writer unexpectedly opened the source".into())
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn an_open_text_file_can_be_written_and_an_open_workbook_cannot()
    -> Result<(), Box<dyn std::error::Error>> {
        let fixture = TempFixture::file("log", b"original\nsecond\n")?;
        let (engine, first) = open(&fixture)?;
        assert_eq!(cell_text(&first, 0, 1)?, "original");
        OpenOptions::new()
            .append(true)
            .open(fixture.path())?
            .write_all(b"third\n")?;
        let token = CancellationToken::new();
        let unchanged = engine.snapshot(0, &token, token.snapshot())?;
        assert_eq!(unchanged.len(), 2);
        assert_eq!(cell_text(&unchanged, 1, 1)?, "second");

        let book = TempFixture::file("xlsx", b"PK")?;
        let held = super::open_source_file(book.path(), super::DocumentAccess::NoWriters)?;
        require_write_sharing_violation(OpenOptions::new().append(true).open(book.path()))?;
        require_write_sharing_violation(
            OpenOptions::new()
                .write(true)
                .truncate(true)
                .open(book.path()),
        )?;
        drop(held);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn unix_retained_snapshot_keeps_an_append_out_and_detects_truncate_and_rewrite()
    -> Result<(), Box<dyn std::error::Error>> {
        let token = CancellationToken::new();

        let append_fixture = TempFixture::file("log", b"original\nsecond\n")?;
        let (append_engine, first) = open(&append_fixture)?;
        assert_eq!(cell_text(&first, 0, 1)?, "original");
        let mut append_writer = OpenOptions::new()
            .append(true)
            .open(append_fixture.path())?;
        append_writer.write_all(b"third\n")?;
        append_writer.flush()?;
        drop(append_writer);
        let unchanged = append_engine.snapshot(0, &token, token.snapshot())?;
        assert_eq!(unchanged.len(), 2);
        assert_eq!(cell_text(&unchanged, 1, 1)?, "second");

        let truncate_fixture = TempFixture::file("log", b"original\nsecond\n")?;
        let (truncate_engine, _) = open(&truncate_fixture)?;
        let truncate_writer = OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(truncate_fixture.path())?;
        drop(truncate_writer);
        assert!(matches!(
            truncate_engine.snapshot(0, &token, token.snapshot()),
            Err(DocumentEngineError::SourceChanged {
                change: leanrows_core::SourceChange::Shrank,
                expected_size: 16,
                actual_size: 0,
            })
        ));
        assert!(matches!(
            truncate_engine.snapshot(0, &token, token.snapshot()),
            Err(DocumentEngineError::SourceIntegrityLost)
        ));

        let rewrite_fixture = TempFixture::file("log", b"original\nsecond\n")?;
        let (rewrite_engine, _) = open(&rewrite_fixture)?;
        let mut rewrite_writer = OpenOptions::new()
            .write(true)
            .open(rewrite_fixture.path())?;
        rewrite_writer.write_all(b"modified\nsecond\n")?;
        rewrite_writer.flush()?;
        rewrite_writer
            .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(2))?;
        drop(rewrite_writer);
        assert!(matches!(
            rewrite_engine.snapshot(0, &token, token.snapshot()),
            Err(DocumentEngineError::SourceChanged {
                change: leanrows_core::SourceChange::RevisionChanged,
                expected_size: 16,
                actual_size: 16,
            })
        ));
        assert!(matches!(
            rewrite_engine.snapshot(0, &token, token.snapshot()),
            Err(DocumentEngineError::SourceIntegrityLost)
        ));

        let scan_bytes = b"row\n".repeat(20_000);
        let scan_fixture = TempFixture::file("log", &scan_bytes)?;
        let (mut scan_engine, _) = open(&scan_fixture)?;
        let mut scan_append = OpenOptions::new().append(true).open(scan_fixture.path())?;
        scan_append.write_all(b"extra\n")?;
        scan_append.flush()?;
        drop(scan_append);
        while scan_engine.scan_step(&token, token.snapshot())?.status()
            != super::DocumentScanStatus::Complete
        {}
        assert_eq!(scan_engine.progress().row_count(), 20_000);
        assert_eq!(scan_engine.follow()?, super::SourceUpdate::Grew);
        while scan_engine.scan_step(&token, token.snapshot())?.status()
            != super::DocumentScanStatus::Complete
        {}
        assert_eq!(scan_engine.progress().row_count(), 20_001);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn unix_atomic_replacement_is_detected_by_file_identity_and_poisoned()
    -> Result<(), Box<dyn std::error::Error>> {
        let original = TempFixture::file("log", b"old-one\nold-two\n")?;
        let replacement = TempFixture::file("log", b"new-one\nnew-two\n")?;
        let token = CancellationToken::new();
        let (engine, first) = DocumentEngine::open_sheet_with_options(
            original.path(),
            OpenChoices::default(),
            super::CellEncoding::Utf16,
            crate::platform::portable_platform(),
            &token,
            token.snapshot(),
        )?
        .into_parts();
        assert_eq!(cell_text(&first, 0, 1)?, "old-one");

        // The rename changes the replaced inode's ctime only once the coarse
        // kernel clock has ticked past the time the fixture was written.
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::rename(replacement.path(), original.path())?;

        assert!(matches!(
            engine.snapshot(0, &token, token.snapshot()),
            Err(DocumentEngineError::SourceChanged {
                change: leanrows_core::SourceChange::IdentityChanged,
                ..
            })
        ));
        assert!(matches!(
            engine.snapshot(0, &token, token.snapshot()),
            Err(DocumentEngineError::SourceIntegrityLost)
        ));
        Ok(())
    }

    /// Find and sort read through a cloned handle. Their strong check names an
    /// atomic replacement as an identity change, not as a revision of the
    /// unlinked file whose ctime the rename moved.
    #[cfg(unix)]
    #[test]
    fn unix_query_source_names_atomic_replacement_an_identity_change()
    -> Result<(), Box<dyn std::error::Error>> {
        let original = TempFixture::file("log", b"old-one\nold-two\n")?;
        let replacement = TempFixture::file("log", b"new-one\nnew-two\n")?;
        let token = CancellationToken::new();
        let (engine, _) = DocumentEngine::open_sheet_with_options(
            original.path(),
            OpenChoices::default(),
            super::CellEncoding::Utf16,
            crate::platform::portable_platform(),
            &token,
            token.snapshot(),
        )?
        .into_parts();
        let (source, _) = engine.query_plan()?.into_parts();

        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::rename(replacement.path(), original.path())?;

        let error = source
            .verify_strong_source()
            .err()
            .ok_or("the replaced path was accepted")?;
        assert!(error.to_string().contains("IdentityChanged"), "{error}");
        Ok(())
    }

    #[test]
    fn utf8_cell_encoding_projects_bounded_cells_without_utf16_payload()
    -> Result<(), Box<dyn std::error::Error>> {
        let long_field = "😀".repeat(300);
        let csv_bytes = format!("alpha,beta,\"l1\nl2\"\n{long_field},gamma,omega\n");
        let csv = TempFixture::file("csv", csv_bytes.as_bytes())?;
        let token = CancellationToken::new();
        let (mut engine, first) = DocumentEngine::open_sheet_with_options(
            csv.path(),
            OpenChoices::default(),
            super::CellEncoding::Utf8,
            crate::platform::portable_platform(),
            &token,
            token.snapshot(),
        )?
        .into_parts();
        assert_eq!(first.cell(0, 1), None);

        let rows = first.into_rows();
        let first_cells = rows[0]
            .cells
            .iter()
            .map(|cell| match cell {
                super::EncodedCell::Utf8(text) => Ok(text.as_ref()),
                super::EncodedCell::Utf16(_) => Err(io::Error::other("unexpected UTF-16 cell")),
            })
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(first_cells, vec!["1", "alpha", "beta", r"l1\nl2"]);

        let long_cell = match &rows[1].cells[1] {
            super::EncodedCell::Utf8(text) => text.as_ref(),
            super::EncodedCell::Utf16(_) => return Err("unexpected UTF-16 cell".into()),
        };
        assert!(long_cell.len() <= MAX_PREVIEW_UTF16_UNITS);
        assert!(long_cell.ends_with(" ..."));

        let mut hidden = crate::columns::HiddenColumns::NONE;
        assert!(hidden.hide(2, 3));
        engine.set_hidden_columns(hidden);
        let masked = engine.snapshot(0, &token, token.snapshot())?.into_rows();
        assert!(matches!(&masked[0].cells[2], super::EncodedCell::Utf8(s) if s.is_empty()));
        Ok(())
    }

    #[test]
    fn platform_hooks_enforce_volume_and_handle_identity_contracts()
    -> Result<(), Box<dyn std::error::Error>> {
        #[derive(Debug)]
        struct RemoteVolumePlatform;

        impl crate::platform::PlatformHooks for RemoteVolumePlatform {
            fn ensure_local_volume(&self, _path: &Path) -> Result<(), DocumentEngineError> {
                Err(DocumentEngineError::RemotePathUnsupported)
            }
        }

        #[derive(Debug)]
        struct RotatingIdentityPlatform {
            rotate: std::sync::atomic::AtomicBool,
            lose_evidence: bool,
        }

        impl crate::platform::PlatformHooks for RotatingIdentityPlatform {
            fn capture_handle_fingerprint(
                &self,
                file: &std::fs::File,
            ) -> io::Result<Option<leanrows_core::SourceFingerprint>> {
                let changed = self.rotate.load(Ordering::Acquire);
                if self.lose_evidence && changed {
                    return Ok(None);
                }
                let size = file.metadata()?.len();
                let object = if changed { 2 } else { 1 };
                Ok(Some(leanrows_core::SourceFingerprint::with_evidence(
                    size,
                    Some(leanrows_core::SourceIdentity::new(1, object)),
                    None,
                )))
            }
        }

        let fixture = TempFixture::file("log", b"row1\nrow2\n")?;
        let token = CancellationToken::new();

        let remote: std::sync::Arc<dyn crate::platform::PlatformHooks> =
            std::sync::Arc::new(RemoteVolumePlatform);
        assert!(matches!(
            DocumentEngine::open_sheet_with_options(
                fixture.path(),
                OpenChoices::default(),
                super::CellEncoding::Utf16,
                remote,
                &token,
                token.snapshot(),
            ),
            Err(DocumentEngineError::RemotePathUnsupported)
        ));

        let rotating = std::sync::Arc::new(RotatingIdentityPlatform {
            rotate: std::sync::atomic::AtomicBool::new(false),
            lose_evidence: false,
        });
        let rotating_hook: std::sync::Arc<dyn crate::platform::PlatformHooks> =
            std::sync::Arc::clone(&rotating) as _;
        let (engine, _) = DocumentEngine::open_sheet_with_options(
            fixture.path(),
            OpenChoices::default(),
            super::CellEncoding::Utf16,
            rotating_hook,
            &token,
            token.snapshot(),
        )?
        .into_parts();
        rotating.rotate.store(true, Ordering::Release);
        assert!(matches!(
            engine.snapshot(0, &token, token.snapshot()),
            Err(DocumentEngineError::SourceChanged {
                change: leanrows_core::SourceChange::IdentityChanged,
                ..
            })
        ));
        assert!(matches!(
            engine.snapshot(0, &token, token.snapshot()),
            Err(DocumentEngineError::SourceIntegrityLost)
        ));

        let losing = std::sync::Arc::new(RotatingIdentityPlatform {
            rotate: std::sync::atomic::AtomicBool::new(false),
            lose_evidence: true,
        });
        let losing_hook: std::sync::Arc<dyn crate::platform::PlatformHooks> =
            std::sync::Arc::clone(&losing) as _;
        let (losing_engine, _) = DocumentEngine::open_sheet_with_options(
            fixture.path(),
            OpenChoices::default(),
            super::CellEncoding::Utf16,
            losing_hook,
            &token,
            token.snapshot(),
        )?
        .into_parts();
        losing.rotate.store(true, Ordering::Release);
        assert!(matches!(
            losing_engine.snapshot(0, &token, token.snapshot()),
            Err(DocumentEngineError::SourceChanged {
                change: leanrows_core::SourceChange::EvidenceLost,
                ..
            })
        ));
        Ok(())
    }
}
