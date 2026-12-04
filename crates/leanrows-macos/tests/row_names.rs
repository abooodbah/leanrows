//! `VoiceOver`'s names for grid rows: the name the worker composed for each
//! cached row, as the Windows and GTK grids use it, and the row number alone
//! while the worker has not sent the row.

use leanrows_macos::row_names::row_name;
use leanrows_shell::{CachedRow, DisplayCell, ImmutableRowCache};

fn row(display_rank: u64, file_row: u64, fields: &[&str]) -> CachedRow {
    let mut cells = vec![DisplayCell::new_utf8(&(file_row + 1).to_string())];
    cells.extend(fields.iter().map(|field| DisplayCell::new_utf8(field)));
    CachedRow::new_at_rank(display_rank, file_row, cells)
}

fn shared_name(cache: &ImmutableRowCache, display_rank: u64) -> Option<String> {
    cache.accessible_name(display_rank).map(|name| {
        let units = name.as_utf16();
        String::from_utf16_lossy(units.strip_suffix(&[0]).unwrap_or(units))
    })
}

#[test]
fn a_cached_row_is_named_by_the_name_the_worker_composed() {
    let cache = ImmutableRowCache::new(vec![row(4, 4, &["alpha", "", "omega"])]);
    assert_eq!(Some(row_name(&cache, 4)), shared_name(&cache, 4));
}

#[test]
fn a_sorted_row_keeps_its_row_in_the_file() {
    let cache = ImmutableRowCache::new(vec![row(0, 749_999, &["r749999_c0"])]);
    let name = row_name(&cache, 0);
    assert_eq!(Some(name.clone()), shared_name(&cache, 0));
    assert!(name.starts_with("Row 750000;"), "{name}");
}

#[test]
fn a_row_not_yet_sent_is_named_by_its_number_alone() {
    let cache = ImmutableRowCache::new(vec![row(4, 4, &["alpha"])]);
    assert_eq!(row_name(&cache, 9), "Row 10");
}
