//! Sorting one worksheet of an `.xlsx` workbook.
//!
//! A worksheet is compressed XML that can only be read forward from a few
//! checkpoints, so a sorted view cannot re-read scattered rows from it in
//! time. The session reads the sheet once, in order, and writes three files
//! in its sort folder: the sort key of every row as a one-column CSV, the
//! shown cells of every row, and each row's offset in that second file. The
//! keys are sorted by the CSV sort, and a sorted page reads its rows back
//! from the row file. All three files count against the sort's disk quota
//! and are removed with the session or the finished order.
use super::storage::{DiskFile, Owner, Reservation, read_exact_at};
use super::{
    SortConfig, SortError, SortMode, SortPhase, SortResources, SortSession, SortStep, SortedOrder,
};
use crate::{
    CancellationGeneration, CancellationToken, CsvDialect, PositionedRead, SourceFingerprint,
    TextEncoding, ViewportFormat, XlsxError, XlsxRow, XlsxRowLimits, XlsxRowReader, XlsxWorkbook,
};
use std::{fs::File, io, path::Path, sync::Arc};

/// Ledger charge for the sheet reader (its 32 KiB inflate window and
/// stream state) and one row of at most 4 KiB of text while the sheet is
/// read. The three file writers charge their own 64 KiB buffers.
const READER_BYTES: u64 = 128 * 1024;
/// Rows read in one step at most, so a sheet of empty rows still yields.
const STEP_ROWS: usize = 65_536;
/// A step also stops after this many uncompressed bytes per compressed
/// byte of its budget, as a sheet scan does.
const PRODUCED_FACTOR: u64 = 16;
/// Largest row the row file can hold: 64 cells of at most 1 KiB of text
/// within a 4 KiB row, with their headers, and some room.
const MAX_STORED_ROW: u64 = 64 * 1024;

/// A sort of one worksheet by one column. It runs in bounded steps on the
/// caller's thread; dropping it removes its files.
pub struct XlsxSortSession {
    resources: Arc<SortResources>,
    config: SortConfig,
    column: usize,
    stage: Stage,
    /// The workbook's file as the sort found it; every step compares it, as
    /// a CSV sort compares its source.
    snapshot: SourceFingerprint,
}

enum Stage {
    Reading(Box<Reading>),
    Sorting(Box<Sorting>),
    Cancelled,
    Taken,
}

struct Reading {
    reader: XlsxRowReader,
    owner: Arc<Owner>,
    keys: DiskFile,
    rows: DiskFile,
    offsets: DiskFile,
    count: u64,
    buffer: Vec<u8>,
    _memory: Reservation,
}

/// The key file, read by the CSV sort. It is this session's own scratch
/// file in a folder it holds and nothing else writes it, so the sort checks
/// its size only, not the file times and identity it checks for a user's
/// file.
pub(super) struct KeyFile(File);

impl PositionedRead for KeyFile {
    fn size(&self) -> io::Result<u64> {
        Ok(self.0.metadata()?.len())
    }

    fn read_at(&self, offset: u64, destination: &mut [u8]) -> io::Result<usize> {
        crate::source::positioned_file_read(&self.0, offset, destination)
    }
}

struct Sorting {
    session: SortSession<KeyFile>,
    rows: SortedRows,
    _keys: DiskFile,
    /// Compressed size of the sheet part, the progress scale.
    total: u64,
}

/// The shown rows of a sorted worksheet, by source row.
pub(super) struct SortedRows {
    rows: DiskFile,
    offsets: DiskFile,
    count: u64,
}

impl XlsxSortSession {
    /// Prepares a sort of `sheet` by `config.request`. `config.format` is
    /// not used: the keys are written as a one-column CSV.
    ///
    /// # Errors
    /// Returns an error when the sheet cannot be read, the ledger has no room
    /// for the reader, or the sort folder cannot be created.
    pub fn new<R: PositionedRead + ?Sized>(
        source: &R,
        workbook: &XlsxWorkbook,
        sheet: usize,
        config: SortConfig,
        resources: Arc<SortResources>,
        directory: &Path,
    ) -> Result<Self, SortError> {
        if config.batch_capacity == 0 || config.merge_fan_in < 2 || config.step_bytes == 0 {
            return Err(SortError::InvalidConfig);
        }
        let snapshot = SourceFingerprint::capture(source)?;
        let memory = resources.reserve(READER_BYTES, true)?;
        let reader = XlsxRowReader::new(source, workbook, sheet, XlsxRowLimits::standard())
            .map_err(|error| SortError::Xlsx(Box::new(error)))?;
        resources.retry_cleanup();
        let owner = Owner::create(directory, &resources)?;
        let keys = DiskFile::create(&owner, &resources, "sheet-keys.csv")?;
        let rows = DiskFile::create(&owner, &resources, "sheet-rows.bin")?;
        let offsets = DiskFile::create(&owner, &resources, "sheet-offsets.bin")?;
        let mut buffer = Vec::new();
        buffer
            .try_reserve_exact(8 * 1024)
            .map_err(|_| SortError::Allocation)?;
        let column = config.request.column;
        let mut config = config;
        config.format = ViewportFormat::Delimited(CsvDialect::csv());
        // Cell text, and so every key, is UTF-8 whatever the caller passes.
        config.encoding = TextEncoding::Utf8;
        config.request.column = 0;
        Ok(Self {
            resources,
            config,
            column,
            snapshot,
            stage: Stage::Reading(Box::new(Reading {
                reader,
                owner,
                keys,
                rows,
                offsets,
                count: 0,
                buffer,
                _memory: memory,
            })),
        })
    }

    /// Does one bounded step: reads rows of the sheet into the files, then
    /// sorts the keys.
    ///
    /// # Errors
    /// Returns an error when the sheet cannot be read or fails its checks,
    /// a file cannot be written, or the disk quota or ledger is exceeded.
    pub fn advance<R: PositionedRead + ?Sized>(
        &mut self,
        source: &R,
        workbook: &XlsxWorkbook,
        token: &CancellationToken,
        generation: CancellationGeneration,
    ) -> Result<SortStep, SortError> {
        if token.is_cancelled(generation) {
            self.stage = Stage::Cancelled;
        }
        if self
            .snapshot
            .compare(SourceFingerprint::capture(source)?)
            .is_changed()
        {
            return Err(SortError::SourceChanged);
        }
        match &mut self.stage {
            Stage::Reading(reading) => {
                match reading.step(
                    source,
                    workbook,
                    self.column,
                    self.config.request.mode,
                    self.config.step_bytes,
                    token,
                    generation,
                ) {
                    Ok(true) => {}
                    Ok(false) => return Ok(reading.progress()),
                    Err(SortError::Xlsx(error)) if matches!(*error, XlsxError::Cancelled) => {
                        self.stage = Stage::Cancelled;
                        return Ok(Self::cancelled());
                    }
                    Err(error) => return Err(error),
                }
                self.start_sort()?;
                Ok(self.progress(None))
            }
            Stage::Sorting(sorting) => {
                let step = sorting.session.advance(token, generation)?;
                if step.phase == SortPhase::Cancelled {
                    self.stage = Stage::Cancelled;
                }
                Ok(self.progress(Some(step)))
            }
            Stage::Cancelled | Stage::Taken => Ok(Self::cancelled()),
        }
    }

    /// The finished order, with the sorted worksheet's rows.
    ///
    /// # Errors
    /// Returns an error when the sort has not completed.
    pub fn into_order(mut self) -> Result<SortedOrder, SortError> {
        let Stage::Sorting(sorting) = std::mem::replace(&mut self.stage, Stage::Taken) else {
            return Err(SortError::InvalidConfig);
        };
        let Sorting { session, rows, .. } = *sorting;
        let mut order = session.into_order()?;
        if order.count != rows.count {
            return Err(SortError::InvalidScratch);
        }
        order.rows = Some(rows);
        Ok(order)
    }

    /// Ends the reading: the files are flushed and their buffers and the
    /// reader's charge released before the CSV sort reserves its own.
    fn start_sort(&mut self) -> Result<(), SortError> {
        let Stage::Reading(reading) = std::mem::replace(&mut self.stage, Stage::Taken) else {
            return Err(SortError::InvalidConfig);
        };
        let Reading {
            reader,
            owner,
            mut keys,
            mut rows,
            mut offsets,
            count,
            buffer,
            _memory: memory,
        } = *reading;
        let total = reader.compressed_total();
        drop((reader, buffer, memory));
        let end = rows.bytes;
        offsets.append(&end.to_le_bytes())?;
        keys.finish_writing()?;
        rows.finish_writing()?;
        offsets.finish_writing()?;
        let source = KeyFile(keys.file.try_clone()?);
        let session = SortSession::in_owner(source, self.config, self.resources.clone(), owner)?;
        self.stage = Stage::Sorting(Box::new(Sorting {
            session,
            rows: SortedRows {
                rows,
                offsets,
                count,
            },
            _keys: keys,
            total,
        }));
        Ok(())
    }

    fn progress(&self, step: Option<SortStep>) -> SortStep {
        match (&self.stage, step) {
            // The sheet has been read; the key file's own scan is short.
            (Stage::Sorting(sorting), step) => SortStep {
                scanned_bytes: sorting.total,
                source_bytes: sorting.total,
                ..step.unwrap_or_else(|| sorting.session.progress())
            },
            (Stage::Reading(reading), _) => reading.progress(),
            (_, step) => step.unwrap_or_else(Self::cancelled),
        }
    }

    const fn cancelled() -> SortStep {
        SortStep {
            phase: SortPhase::Cancelled,
            scanned_bytes: 0,
            source_bytes: 0,
            records: 0,
            merge_passes: 0,
        }
    }
}

impl Reading {
    /// Reads rows until the step budget is used. True once the sheet has
    /// been read to its end.
    #[allow(
        clippy::too_many_arguments,
        reason = "source, workbook, key column and mode, budget and cancellation"
    )]
    fn step<R: PositionedRead + ?Sized>(
        &mut self,
        source: &R,
        workbook: &XlsxWorkbook,
        column: usize,
        mode: SortMode,
        budget: usize,
        token: &CancellationToken,
        generation: CancellationGeneration,
    ) -> Result<bool, SortError> {
        let budget = budget as u64;
        let start_read = self.reader.compressed_read();
        let start_produced = self.reader.produced();
        for _ in 0..STEP_ROWS {
            let Some(row) = self
                .reader
                .next_row(source, workbook, token, generation)
                .map_err(|error| SortError::Xlsx(Box::new(error)))?
            else {
                return Ok(true);
            };
            self.write(&row, column, mode)?;
            if self.reader.compressed_read() - start_read >= budget
                || self.reader.produced() - start_produced >= budget.saturating_mul(PRODUCED_FACTOR)
            {
                break;
            }
        }
        Ok(false)
    }

    /// Appends one row's key, shown cells and offset.
    fn write(&mut self, row: &XlsxRow, column: usize, mode: SortMode) -> Result<(), SortError> {
        let cell = row.cells().get(column);
        let key = match (mode, cell) {
            (SortMode::Numeric, Some(cell)) => cell.serial().unwrap_or(cell.bytes()),
            (SortMode::Text, Some(cell)) => cell.bytes(),
            (_, None) => &[],
        };
        self.buffer.clear();
        self.buffer.push(b'"');
        for byte in key {
            if *byte == b'"' {
                self.buffer.push(b'"');
            }
            self.buffer.push(*byte);
        }
        self.buffer.extend_from_slice(b"\"\n");
        self.keys.append(&self.buffer)?;
        self.offsets.append(&self.rows.bytes.to_le_bytes())?;
        self.buffer.clear();
        row.encode(&mut self.buffer)
            .ok_or(SortError::InvalidScratch)?;
        self.rows.append(&self.buffer)?;
        self.count += 1;
        Ok(())
    }

    fn progress(&self) -> SortStep {
        SortStep {
            phase: SortPhase::Extracting,
            scanned_bytes: self.reader.compressed_read(),
            source_bytes: self.reader.compressed_total(),
            records: self.count,
            merge_passes: 0,
        }
    }
}

impl SortedRows {
    /// The shown row `index` of the sheet.
    fn row(&self, index: u64) -> Result<XlsxRow, SortError> {
        if index >= self.count {
            return Err(SortError::InvalidScratch);
        }
        let mut bounds = [0_u8; 16];
        read_exact_at(&self.offsets.file, index * 8, &mut bounds)?;
        let (start, end) = bounds.split_at(8);
        let start = u64::from_le_bytes(start.try_into().map_err(|_| SortError::InvalidScratch)?);
        let end = u64::from_le_bytes(end.try_into().map_err(|_| SortError::InvalidScratch)?);
        if start > end || end > self.rows.bytes || end - start > MAX_STORED_ROW {
            return Err(SortError::InvalidScratch);
        }
        let length = usize::try_from(end - start).map_err(|_| SortError::InvalidScratch)?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(length)
            .map_err(|_| SortError::Allocation)?;
        bytes.resize(length, 0);
        read_exact_at(&self.rows.file, start, &mut bytes)?;
        XlsxRow::decode(index, &bytes).ok_or(SortError::InvalidScratch)
    }
}

impl SortedOrder {
    /// The worksheet row at `rank` in the sorted order, with its shown cells.
    ///
    /// # Errors
    /// Returns an error when this order is not a worksheet's, or its files
    /// cannot be read or are not as written.
    pub fn xlsx_row(&self, rank: u64) -> Result<XlsxRow, SortError> {
        let rows = self.rows.as_ref().ok_or(SortError::InvalidScratch)?;
        rows.row(self.record_at(rank)?.source_row)
    }
}
