//! Proportional set size (PSS) from `/proc/self/smaps_rollup`, the measure
//! the Linux memory budget uses.

/// The `Pss:` line of an `smaps_rollup` text, in bytes.
#[must_use]
pub fn pss_bytes_from_rollup(rollup: &str) -> Option<u64> {
    let line = rollup.lines().find(|line| line.starts_with("Pss:"))?;
    let mut parts = line.split_whitespace().skip(1);
    let value: u64 = parts.next()?.parse().ok()?;
    match parts.next() {
        Some("kB") => value.checked_mul(1024),
        _ => None,
    }
}

/// This process's PSS in bytes.
///
/// # Errors
/// Returns an error when `/proc/self/smaps_rollup` cannot be read or has no
/// `Pss:` line in kB.
pub fn current_pss_bytes() -> Result<u64, String> {
    let rollup = std::fs::read_to_string("/proc/self/smaps_rollup")
        .map_err(|error| format!("cannot read /proc/self/smaps_rollup: {error}"))?;
    pss_bytes_from_rollup(&rollup).ok_or_else(|| String::from("smaps_rollup has no Pss line in kB"))
}

#[cfg(test)]
mod tests {
    use super::pss_bytes_from_rollup;

    /// The `smaps_rollup` layout, with Linux's field names. The values are
    /// examples, not a measurement.
    const ROLLUP: &str = "\
55d0c8a3d000-7ffd1b9fe000 ---p 00000000 00:00 0                          [rollup]
Rss:               27776 kB
Pss:               19462 kB
Pss_Dirty:          4100 kB
Pss_Anon:           3720 kB
Pss_File:          15362 kB
Pss_Shmem:           380 kB
Shared_Clean:      10196 kB
";

    #[test]
    fn the_pss_line_is_read_in_bytes() {
        assert_eq!(pss_bytes_from_rollup(ROLLUP), Some(19_462 * 1024));
    }

    #[test]
    fn pss_dirty_and_other_pss_lines_are_not_taken_for_pss() {
        let only_dirty = "Rss: 10 kB\nPss_Dirty: 7 kB\n";
        assert_eq!(pss_bytes_from_rollup(only_dirty), None);
    }

    #[test]
    fn a_line_without_kb_is_refused() {
        assert_eq!(pss_bytes_from_rollup("Pss: 12\n"), None);
        assert_eq!(pss_bytes_from_rollup("Pss: 12 MB\n"), None);
        assert_eq!(pss_bytes_from_rollup("Pss: twelve kB\n"), None);
    }
}
