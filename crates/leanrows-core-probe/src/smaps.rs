//! Linux `/proc/self/smaps_rollup` and `/proc/self/smaps` parser with mapping categorization.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

/// Process-wide memory counters read from `/proc/self/smaps_rollup`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RollupMemory {
    /// Total resident set size in bytes.
    pub rss_bytes: u64,
    /// Proportional set size in bytes.
    pub pss_bytes: u64,
    /// Private clean resident bytes.
    pub private_clean_bytes: u64,
    /// Private dirty resident bytes.
    pub private_dirty_bytes: u64,
    /// Shared clean resident bytes.
    pub shared_clean_bytes: u64,
    /// Shared dirty resident bytes.
    pub shared_dirty_bytes: u64,
    /// Anonymous resident bytes reported by the kernel.
    pub anonymous_bytes: u64,
}

impl RollupMemory {
    /// Unique set size (`Private_Clean + Private_Dirty`) in bytes.
    #[must_use]
    pub const fn uss_bytes(self) -> u64 {
        self.private_clean_bytes
            .saturating_add(self.private_dirty_bytes)
    }

    /// Total shared resident size (`Shared_Clean + Shared_Dirty`) in bytes.
    #[must_use]
    pub const fn shared_bytes(self) -> u64 {
        self.shared_clean_bytes
            .saturating_add(self.shared_dirty_bytes)
    }
}

/// Aggregated memory counters for one `/proc/self/smaps` group or pathname.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MappingStats {
    /// Count of VMAs in this group.
    pub vma_count: u64,
    /// Virtual address span in bytes.
    pub virtual_bytes: u64,
    /// Resident set size in bytes.
    pub rss_bytes: u64,
    /// Proportional set size in bytes.
    pub pss_bytes: u64,
    /// Private clean resident bytes.
    pub private_clean_bytes: u64,
    /// Private dirty resident bytes.
    pub private_dirty_bytes: u64,
    /// Shared clean resident bytes.
    pub shared_clean_bytes: u64,
    /// Shared dirty resident bytes.
    pub shared_dirty_bytes: u64,
    /// Anonymous resident bytes.
    pub anonymous_bytes: u64,
}

impl MappingStats {
    /// Unique set size (`Private_Clean + Private_Dirty`) in bytes.
    #[must_use]
    pub const fn uss_bytes(self) -> u64 {
        self.private_clean_bytes
            .saturating_add(self.private_dirty_bytes)
    }

    /// Total shared resident size (`Shared_Clean + Shared_Dirty`) in bytes.
    #[must_use]
    pub const fn shared_bytes(self) -> u64 {
        self.shared_clean_bytes
            .saturating_add(self.shared_dirty_bytes)
    }

    fn accumulate(&mut self, other: &Self) {
        self.vma_count = self.vma_count.saturating_add(other.vma_count);
        self.virtual_bytes = self.virtual_bytes.saturating_add(other.virtual_bytes);
        self.rss_bytes = self.rss_bytes.saturating_add(other.rss_bytes);
        self.pss_bytes = self.pss_bytes.saturating_add(other.pss_bytes);
        self.private_clean_bytes = self
            .private_clean_bytes
            .saturating_add(other.private_clean_bytes);
        self.private_dirty_bytes = self
            .private_dirty_bytes
            .saturating_add(other.private_dirty_bytes);
        self.shared_clean_bytes = self
            .shared_clean_bytes
            .saturating_add(other.shared_clean_bytes);
        self.shared_dirty_bytes = self
            .shared_dirty_bytes
            .saturating_add(other.shared_dirty_bytes);
        self.anonymous_bytes = self.anonymous_bytes.saturating_add(other.anonymous_bytes);
    }
}

/// Parsed `/proc/self/smaps` snapshot grouped by category and normalized pathname.
#[derive(Clone, Debug, Default)]
pub struct SmapsBreakdown {
    /// Rollup totals summed from all VMAs.
    pub total: MappingStats,
    /// Totals grouped by functional/library bucket.
    pub groups: BTreeMap<String, MappingStats>,
    /// Totals grouped by exact normalized mapping path or pseudo-name.
    pub by_path: BTreeMap<String, MappingStats>,
}

/// Reads `/proc/self/smaps_rollup`.
///
/// # Errors
/// Returns an error if `/proc/self/smaps_rollup` cannot be read or parsed.
pub fn read_smaps_rollup() -> Result<RollupMemory, String> {
    let text = std::fs::read_to_string("/proc/self/smaps_rollup")
        .map_err(|error| format!("failed to read /proc/self/smaps_rollup: {error}"))?;
    parse_smaps_rollup(&text)
}

/// Parses the contents of a Linux `smaps_rollup` proc file.
///
/// # Errors
/// Returns an error if any metric line cannot be parsed.
pub fn parse_smaps_rollup(text: &str) -> Result<RollupMemory, String> {
    let mut mem = RollupMemory::default();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("Rss:") {
            mem.rss_bytes = parse_kib_field(rest)?;
        } else if let Some(rest) = line.strip_prefix("Pss:") {
            mem.pss_bytes = parse_kib_field(rest)?;
        } else if let Some(rest) = line.strip_prefix("Private_Clean:") {
            mem.private_clean_bytes = parse_kib_field(rest)?;
        } else if let Some(rest) = line.strip_prefix("Private_Dirty:") {
            mem.private_dirty_bytes = parse_kib_field(rest)?;
        } else if let Some(rest) = line.strip_prefix("Shared_Clean:") {
            mem.shared_clean_bytes = parse_kib_field(rest)?;
        } else if let Some(rest) = line.strip_prefix("Shared_Dirty:") {
            mem.shared_dirty_bytes = parse_kib_field(rest)?;
        } else if let Some(rest) = line.strip_prefix("Anonymous:") {
            mem.anonymous_bytes = parse_kib_field(rest)?;
        }
    }
    Ok(mem)
}

/// Reads and parses `/proc/self/smaps`.
///
/// # Errors
/// Returns an error if `/proc/self/smaps` cannot be opened or read.
pub fn read_smaps_breakdown(exe_name: &str) -> Result<SmapsBreakdown, String> {
    let file = File::open("/proc/self/smaps")
        .map_err(|error| format!("failed to open /proc/self/smaps: {error}"))?;
    parse_smaps_reader(BufReader::new(file), exe_name)
}

/// Parses a reader containing Linux `/proc/<pid>/smaps` text.
///
/// # Errors
/// Returns an error if reading fails or numeric fields are invalid.
pub fn parse_smaps_reader<R: BufRead>(
    mut reader: R,
    exe_name: &str,
) -> Result<SmapsBreakdown, String> {
    let mut breakdown = SmapsBreakdown::default();
    let mut line = String::new();
    let mut current_path: Option<String> = None;
    let mut current_stats = MappingStats::default();

    loop {
        line.clear();
        let n = reader
            .read_line(&mut line)
            .map_err(|error| format!("failed reading smaps line: {error}"))?;
        if n == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if let Some((path, vbytes)) = parse_vma_header(trimmed) {
            if let Some(prev_path) = current_path.take() {
                record_vma(&mut breakdown, &prev_path, current_stats, exe_name);
            }
            current_path = Some(path);
            current_stats = MappingStats {
                vma_count: 1,
                virtual_bytes: vbytes,
                ..MappingStats::default()
            };
        } else if current_path.is_some() {
            apply_vma_metric(trimmed, &mut current_stats)?;
        }
    }
    if let Some(last_path) = current_path.take() {
        record_vma(&mut breakdown, &last_path, current_stats, exe_name);
    }
    Ok(breakdown)
}

fn record_vma(breakdown: &mut SmapsBreakdown, raw_path: &str, stats: MappingStats, exe_name: &str) {
    breakdown.total.accumulate(&stats);
    let group = classify_mapping(raw_path, exe_name);
    breakdown
        .groups
        .entry(String::from(group))
        .or_default()
        .accumulate(&stats);

    let normalized = if raw_path.is_empty() {
        String::from("[anonymous]")
    } else {
        String::from(raw_path)
    };
    breakdown
        .by_path
        .entry(normalized)
        .or_default()
        .accumulate(&stats);
}

fn parse_vma_header(line: &str) -> Option<(String, u64)> {
    let mut parts = line.splitn(6, ' ');
    let range = parts.next()?;
    let (start_hex, end_hex) = range.split_once('-')?;
    if !start_hex.bytes().all(|b| b.is_ascii_hexdigit())
        || !end_hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let start = u64::from_str_radix(start_hex, 16).ok()?;
    let end = u64::from_str_radix(end_hex, 16).ok()?;
    let perms = parts.next()?;
    if perms.len() != 4 {
        return None;
    }
    let _offset = parts.next()?;
    let _dev = parts.next()?;
    let _inode = parts.next()?;
    let path = parts.next().map_or("", str::trim).to_owned();
    Some((path, end.saturating_sub(start)))
}

fn apply_vma_metric(line: &str, stats: &mut MappingStats) -> Result<(), String> {
    if let Some(rest) = line.strip_prefix("Rss:") {
        stats.rss_bytes = parse_kib_field(rest)?;
    } else if let Some(rest) = line.strip_prefix("Pss:") {
        stats.pss_bytes = parse_kib_field(rest)?;
    } else if let Some(rest) = line.strip_prefix("Private_Clean:") {
        stats.private_clean_bytes = parse_kib_field(rest)?;
    } else if let Some(rest) = line.strip_prefix("Private_Dirty:") {
        stats.private_dirty_bytes = parse_kib_field(rest)?;
    } else if let Some(rest) = line.strip_prefix("Shared_Clean:") {
        stats.shared_clean_bytes = parse_kib_field(rest)?;
    } else if let Some(rest) = line.strip_prefix("Shared_Dirty:") {
        stats.shared_dirty_bytes = parse_kib_field(rest)?;
    } else if let Some(rest) = line.strip_prefix("Anonymous:") {
        stats.anonymous_bytes = parse_kib_field(rest)?;
    }
    Ok(())
}

fn parse_kib_field(rest: &str) -> Result<u64, String> {
    let kib = rest
        .split_whitespace()
        .next()
        .ok_or_else(|| String::from("missing kB number in smaps"))?
        .parse::<u64>()
        .map_err(|error| format!("invalid kB number in smaps: {error}"))?;
    Ok(kib * 1_024)
}

/// Classifies a VMA pathname from `/proc/<pid>/smaps` into a breakdown bucket.
#[must_use]
pub fn classify_mapping(raw_path: &str, exe_name: &str) -> &'static str {
    let trimmed = raw_path.strip_suffix(" (deleted)").unwrap_or(raw_path);
    if trimmed == "[heap]" {
        return "[heap]";
    }
    if trimmed.starts_with("[stack") {
        return "[stack]";
    }
    if matches!(trimmed, "[vdso]" | "[vvar]" | "[vsyscall]") {
        return "[vdso]/[vvar]";
    }
    if is_gpu_or_shm(trimmed) {
        return "GPU/DRM and X11 SHM buffers";
    }
    if trimmed.is_empty()
        || trimmed.starts_with("[anon:")
        || trimmed.starts_with("anon_inode:")
        || trimmed.starts_with("memfd:")
        || trimmed.starts_with("/memfd:")
    {
        return "Anonymous mappings";
    }

    let file_name = Path::new(trimmed)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    if file_name == exe_name {
        return "Executable binary";
    }
    if is_font_file(trimmed, file_name) {
        return "Font files and fontconfig cache";
    }
    if is_icon_theme_or_schema(trimmed, file_name) {
        return "Icons, themes, schemas and locale data";
    }
    if is_shared_library(file_name) {
        return classify_shared_library(file_name);
    }
    "Other mapped files"
}

fn is_gpu_or_shm(path: &str) -> bool {
    path.starts_with("/dev/dri")
        || path.starts_with("/dev/shm")
        || path.starts_with("/SYSV")
        || path.contains("dmabuf")
        || path.contains("anon_inode:drm")
        || path.contains("xshmfence")
}

fn has_any_ext(file_name: &str, exts: &[&str]) -> bool {
    Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| {
            exts.iter()
                .any(|candidate| e.eq_ignore_ascii_case(candidate))
        })
}

fn is_font_file(path: &str, file_name: &str) -> bool {
    path.contains("/fonts/")
        || path.contains("/fontconfig/")
        || file_name.contains("-le64.cache-")
        || has_any_ext(file_name, &["ttf", "otf", "ttc", "woff", "woff2", "pfb"])
}

fn is_icon_theme_or_schema(path: &str, file_name: &str) -> bool {
    path.contains("/icons/")
        || path.contains("/themes/")
        || path.contains("/pixmaps/")
        || path.contains("/mime/")
        || path.contains("/locale/")
        || file_name == "icon-theme.cache"
        || file_name == "gschemas.compiled"
        || has_any_ext(file_name, &["svg", "png"])
}

fn is_shared_library(file_name: &str) -> bool {
    has_any_ext(file_name, &["so"]) || file_name.contains(".so.")
}

fn classify_shared_library(file_name: &str) -> &'static str {
    if file_name.starts_with("libLLVM") {
        return "libLLVM";
    }
    if file_name.starts_with("libgallium")
        || file_name.starts_with("libGL")
        || file_name.starts_with("libEGL")
        || file_name.starts_with("libgbm")
        || file_name.starts_with("libglapi")
        || file_name.starts_with("libdrm")
        || file_name.starts_with("libvulkan")
        || file_name.starts_with("libxshmfence")
        || file_name.contains("_dri.so")
    {
        return "libgallium/Mesa/GL/Vulkan";
    }
    if file_name.starts_with("libgtk-4") {
        return "libgtk-4";
    }
    if file_name.starts_with("libglib-")
        || file_name.starts_with("libgobject-")
        || file_name.starts_with("libgio-")
        || file_name.starts_with("libgmodule-")
        || file_name.starts_with("libgthread-")
    {
        return "libglib/gobject/gio";
    }
    if file_name.starts_with("libpango") {
        return "libpango";
    }
    if file_name.starts_with("libharfbuzz") {
        return "libharfbuzz";
    }
    if file_name.starts_with("libfontconfig") {
        return "libfontconfig";
    }
    if file_name.starts_with("libcairo") {
        return "libcairo";
    }
    if file_name.starts_with("libgdk_pixbuf") {
        return "libgdk_pixbuf";
    }
    if file_name.starts_with("libgraphene") {
        return "libgraphene";
    }
    if file_name.starts_with("libepoxy") {
        return "libepoxy";
    }
    if file_name.starts_with("libX")
        || file_name.starts_with("libxcb")
        || file_name.starts_with("libwayland")
        || file_name.starts_with("libxkb")
    {
        return "X11/Wayland/xkb";
    }
    if file_name.starts_with("libc.so")
        || file_name.starts_with("ld-linux")
        || file_name.starts_with("libm.so")
        || file_name.starts_with("libstdc++")
        || file_name.starts_with("libgcc_s")
        || file_name.starts_with("libpthread")
        || file_name.starts_with("libdl.so")
    {
        return "libc/libstdc++/runtime";
    }
    "Other shared libraries"
}

/// Escapes a string as a JSON literal body (without surrounding quotes).
#[must_use]
pub fn json_escape(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            c if c <= '\u{1F}' => {
                let _ = write!(escaped, "\\u{:04X}", u32::from(c));
            }
            c => escaped.push(c),
        }
    }
    escaped
}

/// Formats a [`SmapsBreakdown`] and optional [`RollupMemory`] as JSON.
#[must_use]
pub fn breakdown_to_json(rollup: RollupMemory, breakdown: &SmapsBreakdown) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{{");
    let _ = writeln!(
        out,
        "  \"rollup\": {{\"rss_bytes\": {}, \"pss_bytes\": {}, \"private_clean_bytes\": {}, \"private_dirty_bytes\": {}, \"shared_clean_bytes\": {}, \"shared_dirty_bytes\": {}, \"shared_bytes\": {}, \"uss_bytes\": {}, \"anonymous_bytes\": {}}},",
        rollup.rss_bytes,
        rollup.pss_bytes,
        rollup.private_clean_bytes,
        rollup.private_dirty_bytes,
        rollup.shared_clean_bytes,
        rollup.shared_dirty_bytes,
        rollup.shared_bytes(),
        rollup.uss_bytes(),
        rollup.anonymous_bytes,
    );
    let _ = writeln!(out, "  \"smaps_total\": {},", stats_json(&breakdown.total));
    write_stats_map(&mut out, "groups", &breakdown.groups, true);
    write_stats_map(&mut out, "by_path", &breakdown.by_path, false);
    out.push('}');
    out
}

fn write_stats_map(
    out: &mut String,
    field: &str,
    map: &BTreeMap<String, MappingStats>,
    trailing_comma: bool,
) {
    let mut entries: Vec<(&String, &MappingStats)> =
        map.iter().filter(|(_, st)| st.rss_bytes > 0).collect();
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.1.rss_bytes));

    let _ = writeln!(out, "  \"{field}\": {{");
    for (idx, (name, st)) in entries.iter().enumerate() {
        let comma = if idx + 1 < entries.len() { "," } else { "" };
        let _ = writeln!(
            out,
            "    \"{}\": {}{}",
            json_escape(name),
            stats_json(st),
            comma
        );
    }
    let end_comma = if trailing_comma { "," } else { "" };
    let _ = writeln!(out, "  }}{end_comma}");
}

fn stats_json(st: &MappingStats) -> String {
    format!(
        "{{\"vmas\": {}, \"virtual_bytes\": {}, \"rss_bytes\": {}, \"pss_bytes\": {}, \"private_clean_bytes\": {}, \"private_dirty_bytes\": {}, \"shared_clean_bytes\": {}, \"shared_dirty_bytes\": {}, \"shared_bytes\": {}, \"uss_bytes\": {}, \"anonymous_bytes\": {}}}",
        st.vma_count,
        st.virtual_bytes,
        st.rss_bytes,
        st.pss_bytes,
        st.private_clean_bytes,
        st.private_dirty_bytes,
        st.shared_clean_bytes,
        st.shared_dirty_bytes,
        st.shared_bytes(),
        st.uss_bytes(),
        st.anonymous_bytes,
    )
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::{classify_mapping, parse_smaps_reader, parse_smaps_rollup};

    #[test]
    fn parses_smaps_rollup_fields() {
        let sample = "\
00400000-7fffffffe000 ---p 00000000 00:00 0                              [rollup]
Rss:              102400 kB
Pss:               75000 kB
Shared_Clean:      28000 kB
Shared_Dirty:       2000 kB
Private_Clean:      2400 kB
Private_Dirty:     70000 kB
Anonymous:         69500 kB
";
        let rollup = parse_smaps_rollup(sample).unwrap_or_default();
        assert_eq!(rollup.rss_bytes, 102_400 * 1_024);
        assert_eq!(rollup.pss_bytes, 75_000 * 1_024);
        assert_eq!(rollup.uss_bytes(), 72_400 * 1_024);
        assert_eq!(rollup.shared_bytes(), 30_000 * 1_024);
    }

    #[test]
    fn groups_smaps_entries_and_preserves_uss() {
        let sample = "\
555555554000-555555556000 r-xp 00000000 fd:01 10 /tmp/probe-gtk
Size:                  8 kB
Rss:                   8 kB
Pss:                   8 kB
Shared_Clean:          0 kB
Shared_Dirty:          0 kB
Private_Clean:         8 kB
Private_Dirty:         0 kB
Anonymous:             0 kB
VmFlags: rd ex
555555800000-555555900000 rw-p 00000000 00:00 0 [heap]
Size:               1024 kB
Rss:                 512 kB
Pss:                 512 kB
Shared_Clean:          0 kB
Shared_Dirty:          0 kB
Private_Clean:         0 kB
Private_Dirty:       512 kB
Anonymous:           512 kB
7f0000000000-7f0000100000 r-xp 00000000 fd:01 20 /usr/lib/x86_64-linux-gnu/libgtk-4.so.1.1400.5
Size:               1024 kB
Rss:                 400 kB
Pss:                 200 kB
Shared_Clean:        300 kB
Shared_Dirty:          0 kB
Private_Clean:       100 kB
Private_Dirty:         0 kB
Anonymous:             0 kB
7f0001000000-7f0001020000 rw-p 00000000 00:00 0
Size:                128 kB
Rss:                  64 kB
Pss:                  64 kB
Shared_Clean:          0 kB
Shared_Dirty:          0 kB
Private_Clean:         0 kB
Private_Dirty:        64 kB
Anonymous:            64 kB
";
        let breakdown =
            parse_smaps_reader(Cursor::new(sample.as_bytes()), "probe-gtk").unwrap_or_default();
        assert_eq!(breakdown.total.rss_bytes, 984 * 1_024);
        assert_eq!(breakdown.total.uss_bytes(), 684 * 1_024);
        assert_eq!(breakdown.groups["[heap]"].private_dirty_bytes, 512 * 1_024);
        assert_eq!(breakdown.groups["libgtk-4"].shared_bytes(), 300 * 1_024);
        assert_eq!(
            breakdown.groups["Anonymous mappings"].private_dirty_bytes,
            64 * 1_024
        );
    }

    #[test]
    fn classifies_library_and_resource_mappings() {
        assert_eq!(
            classify_mapping("/usr/lib/x86_64-linux-gnu/libLLVM-19.so.1", "spike-gtk"),
            "libLLVM"
        );
        assert_eq!(
            classify_mapping(
                "/usr/lib/x86_64-linux-gnu/dri/kms_swrast_dri.so",
                "spike-gtk"
            ),
            "libgallium/Mesa/GL/Vulkan"
        );
        assert_eq!(
            classify_mapping(
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "spike-gtk"
            ),
            "Font files and fontconfig cache"
        );
        assert_eq!(
            classify_mapping("/usr/share/icons/Adwaita/icon-theme.cache", "spike-gtk"),
            "Icons, themes, schemas and locale data"
        );
        assert_eq!(
            classify_mapping("/SYSV00000000 (deleted)", "spike-gtk"),
            "GPU/DRM and X11 SHM buffers"
        );
    }
}
