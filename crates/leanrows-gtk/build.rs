//! Compiles the bundled icons in `icons/hicolor` into one `GResource`
//! bundle that the Linux binary embeds. Other targets build nothing here.
//!
//! The resource list is made from the files on disk, so an icon drawn by
//! `icons/draw_icons.py` is bundled without editing this file.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Kept equal to `icons::RESOURCE_PATH`; a unit test there reads this file.
const RESOURCE_PATH: &str = "/io/github/abooodbah/leanrows/icons";

fn main() {
    println!("cargo:rerun-if-changed=icons/hicolor");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return;
    }
    if let Err(error) = compile() {
        eprintln!("leanrows-gtk icon bundle: {error}");
        std::process::exit(1);
    }
}

fn compile() -> Result<(), String> {
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR").ok_or("CARGO_MANIFEST_DIR is not set")?;
    let out = std::env::var_os("OUT_DIR").ok_or("OUT_DIR is not set")?;
    let source = Path::new(&manifest).join("icons").join("hicolor");
    let mut files = Vec::new();
    collect_png(&source, &source, &mut files)?;
    files.sort();
    if files.is_empty() {
        return Err(format!("no PNG files under {}", source.display()));
    }

    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<gresources>\n  <gresource prefix=\"{RESOURCE_PATH}\">\n"
    );
    for file in &files {
        let _ = writeln!(xml, "    <file>{file}</file>");
    }
    xml.push_str("  </gresource>\n</gresources>\n");
    let xml_path = PathBuf::from(&out).join("icons.gresource.xml");
    std::fs::write(&xml_path, xml).map_err(|error| format!("cannot write the list: {error}"))?;

    let target = PathBuf::from(&out).join("icons.gresource");
    let status = Command::new("glib-compile-resources")
        .arg("--sourcedir")
        .arg(&source)
        .arg("--target")
        .arg(&target)
        .arg(&xml_path)
        .status()
        .map_err(|error| format!("cannot run glib-compile-resources: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("glib-compile-resources failed: {status}"))
    }
}

/// Every `.png` under `dir`, as a `/`-separated path relative to `root`.
fn collect_png(root: &Path, dir: &Path, files: &mut Vec<String>) -> Result<(), String> {
    let entries = std::fs::read_dir(dir)
        .map_err(|error| format!("cannot read {}: {error}", dir.display()))?;
    for entry in entries {
        let path = entry
            .map_err(|error| format!("cannot read {}: {error}", dir.display()))?
            .path();
        if path.is_dir() {
            collect_png(root, &path, files)?;
        } else if path.extension().is_some_and(|extension| extension == "png") {
            let relative = path
                .strip_prefix(root)
                .map_err(|error| error.to_string())?
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            files.push(relative);
        }
    }
    Ok(())
}
