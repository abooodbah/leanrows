//! Sorting one worksheet of an `.xlsx` workbook.
use super::{SortConfig, SortError, SortStep, SortedOrder};
use crate::{CancellationGeneration, CancellationToken, PositionedRead, XlsxRow, XlsxWorkbook};
use std::{path::Path, sync::Arc};

use super::SortResources;

/// A sort of one worksheet by one column.
pub struct XlsxSortSession {
    _directory: std::path::PathBuf,
}

impl XlsxSortSession {
    /// Prepares a sort of `sheet` by `config.request`.
    ///
    /// # Errors
    /// Sorting a worksheet is not available yet.
    pub fn new<R: PositionedRead + ?Sized>(
        _source: &R,
        _workbook: &XlsxWorkbook,
        _sheet: usize,
        _config: SortConfig,
        _resources: Arc<SortResources>,
        _directory: &Path,
    ) -> Result<Self, SortError> {
        Err(SortError::InvalidConfig)
    }

    /// Does one bounded step of work.
    ///
    /// # Errors
    /// Sorting a worksheet is not available yet.
    pub fn advance<R: PositionedRead + ?Sized>(
        &mut self,
        _source: &R,
        _workbook: &XlsxWorkbook,
        _token: &CancellationToken,
        _generation: CancellationGeneration,
    ) -> Result<SortStep, SortError> {
        Err(SortError::InvalidConfig)
    }

    /// The finished order.
    ///
    /// # Errors
    /// Sorting a worksheet is not available yet.
    pub fn into_order(self) -> Result<SortedOrder, SortError> {
        Err(SortError::InvalidConfig)
    }
}

impl SortedOrder {
    /// The worksheet row at `rank` in the sorted order, with its shown cells.
    ///
    /// # Errors
    /// Sorting a worksheet is not available yet.
    pub fn xlsx_row(&self, _rank: u64) -> Result<XlsxRow, SortError> {
        Err(SortError::InvalidScratch)
    }
}
