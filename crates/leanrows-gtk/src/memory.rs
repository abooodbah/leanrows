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

/// Whether a `/proc/<pid>/maps` text maps librsvg or a gdk-pixbuf SVG
/// loader, the libraries a system SVG icon pulls in: any mapped file whose
/// name contains `svg`.
#[must_use]
pub fn svg_loader_in_maps(maps: &str) -> bool {
    maps.lines().any(|line| {
        let Some(path) = line.split_whitespace().nth(5) else {
            return false;
        };
        let file = path.rsplit('/').next().unwrap_or(path);
        file.contains("svg")
    })
}

/// Whether this process maps librsvg or a gdk-pixbuf SVG loader.
///
/// # Errors
/// Returns an error when `/proc/self/maps` cannot be read.
pub fn svg_loader_mapped() -> Result<bool, String> {
    let maps = std::fs::read_to_string("/proc/self/maps")
        .map_err(|error| format!("cannot read /proc/self/maps: {error}"))?;
    Ok(svg_loader_in_maps(&maps))
}

/// The PSS, in bytes, of the System V shared memory segments in a
/// `/proc/<pid>/smaps` text: the mappings named `/SYSV<key>`, which is how
/// an MIT-SHM image the X server shares with the client shows.
#[must_use]
pub fn sysv_shm_pss_bytes_in_smaps(smaps: &str) -> u64 {
    let mut in_sysv = false;
    let mut total_kb: u64 = 0;
    for line in smaps.lines() {
        let mut fields = line.split_whitespace();
        let first = fields.next().unwrap_or_default();
        if first.contains('-') {
            in_sysv = fields.nth(4).is_some_and(|path| path.starts_with("/SYSV"));
        } else if in_sysv && first == "Pss:" {
            total_kb += fields
                .next()
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(0);
        }
    }
    total_kb * 1024
}

/// This process's System V shared memory PSS in bytes.
///
/// # Errors
/// Returns an error when `/proc/self/smaps` cannot be read.
pub fn current_sysv_shm_pss_bytes() -> Result<u64, String> {
    let smaps = std::fs::read_to_string("/proc/self/smaps")
        .map_err(|error| format!("cannot read /proc/self/smaps: {error}"))?;
    Ok(sysv_shm_pss_bytes_in_smaps(&smaps))
}

#[cfg(test)]
mod tests {
    use super::{pss_bytes_from_rollup, svg_loader_in_maps, sysv_shm_pss_bytes_in_smaps};

    /// `/proc/<pid>/maps` lines. The library paths are the ones the GTK
    /// window mapped under mutter on the ubuntu-24.04 runner with the SVG
    /// loader installed; the addresses and inodes are examples, and the CSV
    /// path is made up to put `svg` in a directory name.
    const SVG_LOADER: &str = "\
7f2b5c000000-7f2b5c004000 r--p 00000000 08:01 4120 /usr/lib/x86_64-linux-gnu/gdk-pixbuf-2.0/2.10.0/loaders/libpixbufloader-svg.so
7f2b5c200000-7f2b5c290000 r--p 00000000 08:01 4133 /usr/lib/x86_64-linux-gnu/librsvg-2.so.2.50.0
";
    const NO_SVG_LOADER: &str = "\
7f2b5d000000-7f2b5d008000 r--p 00000000 08:01 3301 /usr/lib/x86_64-linux-gnu/libgdk_pixbuf-2.0.so.0.4200.10
7f2b5d100000-7f2b5d1b8000 rw-s 00000000 00:01 77 /memfd:gdk-wayland (deleted)
7f2b5d200000-7f2b5d201000 rw-p 00000000 00:00 0
7f2b5d300000-7f2b5d400000 r--p 00000000 08:01 3400 /usr/lib/x86_64-linux-gnu/libxml2.so.2.9.14
7f2b5d500000-7f2b5d600000 r--p 00000000 08:01 5120 /home/runner/svg-exports/table.csv
";

    #[test]
    fn librsvg_and_the_pixbuf_svg_loader_are_found() {
        assert!(svg_loader_in_maps(SVG_LOADER));
        for line in SVG_LOADER.lines() {
            assert!(svg_loader_in_maps(line), "{line}");
        }
    }

    /// A file in a directory named for SVG is not a loader.
    #[test]
    fn gdk_pixbuf_itself_and_other_mappings_are_not_an_svg_loader() {
        assert!(!svg_loader_in_maps(NO_SVG_LOADER));
        assert!(!svg_loader_in_maps(""));
    }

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

    /// Two `smaps` entries. The first is the MIT-SHM segment the X11 window
    /// kept after a redraw of the grid alone under Xvfb: its header line is
    /// the one the ubuntu-24.04 runner printed, Size follows from its
    /// range, and Rss 5060 kB and Pss 2530 kB are what the runner measured.
    /// The heap entry's Pss is from the same reading; its address is an
    /// example.
    const SMAPS: &str = "\
7f0a80fff000-7f0a82fff000 rw-s 00000000 00:01 1474599                    /SYSV00000000 (deleted)
Size:              32768 kB
Rss:                5060 kB
Pss:                2530 kB
5604d2a1e000-5604d2d57000 rw-p 00000000 00:00 0                          [heap]
Size:               3300 kB
Rss:                3300 kB
Pss:                3300 kB
Pss_Dirty:          3300 kB
";

    #[test]
    fn the_sysv_segment_pss_is_read_and_other_mappings_are_not() {
        assert_eq!(sysv_shm_pss_bytes_in_smaps(SMAPS), 2530 * 1024);
        let heap_only = SMAPS.lines().skip(4).collect::<Vec<_>>().join("\n");
        assert_eq!(sysv_shm_pss_bytes_in_smaps(&heap_only), 0);
        assert_eq!(sysv_shm_pss_bytes_in_smaps(""), 0);
    }

    #[test]
    fn a_line_without_kb_is_refused() {
        assert_eq!(pss_bytes_from_rollup("Pss: 12\n"), None);
        assert_eq!(pss_bytes_from_rollup("Pss: 12 MB\n"), None);
        assert_eq!(pss_bytes_from_rollup("Pss: twelve kB\n"), None);
    }
}
