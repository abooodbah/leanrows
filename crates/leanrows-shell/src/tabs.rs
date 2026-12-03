//! The open-file tabs every frontend shows: the limit and the labels.

use std::path::Path;

/// The most files one window keeps open.
///
/// Each open file keeps a worker thread, a file handle, and one bounded row
/// window, so the number of tabs is capped to keep memory bounded.
pub const MAX_OPEN_TABS: usize = 32;

/// Whether a dropped file is one `LeanRows` opens.
#[must_use]
pub fn is_supported_document_path(path: &Path) -> bool {
    path.extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "csv" | "tsv" | "jsonl" | "ndjson" | "log" | "txt" | "xlsx"
            )
        })
}

/// Tab labels for a set of open files: the file name, plus the parent folder
/// when two open files share a name.
#[must_use]
pub fn labels(paths: &[Option<&Path>]) -> Vec<String> {
    let names: Vec<String> = paths
        .iter()
        .map(|path| {
            path.and_then(Path::file_name).map_or_else(
                || String::from("LeanRows"),
                |name| name.to_string_lossy().into_owned(),
            )
        })
        .collect();
    let folded: Vec<String> = names.iter().map(|name| name.to_lowercase()).collect();
    names
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let shared = folded
                .iter()
                .enumerate()
                .any(|(other, candidate)| other != index && *candidate == folded[index]);
            let parent = paths[index]
                .and_then(Path::parent)
                .and_then(Path::file_name);
            match parent {
                Some(parent) if shared => format!("{name} ({})", parent.to_string_lossy()),
                _ => name.clone(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::labels;

    #[test]
    fn labels_add_the_folder_only_when_file_names_collide() {
        // Forward slashes, so the paths split the same on every platform.
        let first = Path::new("/logs/2026/app.log");
        let second = Path::new("/archive/APP.LOG");
        let third = Path::new("/data/rows.csv");
        assert_eq!(
            labels(&[Some(first), Some(second), Some(third), None]),
            vec![
                String::from("app.log (2026)"),
                String::from("APP.LOG (archive)"),
                String::from("rows.csv"),
                String::from("LeanRows"),
            ]
        );
    }
}
