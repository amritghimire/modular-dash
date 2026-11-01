//! Derives the static asset version from the contents of `static/`, so any change to a
//! stylesheet, script, font or icon gives browsers and the service worker a new URL.
//! The large voice files under `static/tts/assets` are versioned separately and skipped.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if !path.ends_with("tts/assets") {
                collect(&path, out);
            }
        } else {
            out.push(path);
        }
    }
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../static");
    println!("cargo:rerun-if-changed={}", root.display());
    let mut files = Vec::new();
    collect(&root, &mut files);
    files.sort();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for file in &files {
        file.strip_prefix(&root).unwrap_or(file).hash(&mut hasher);
        std::fs::read(file).unwrap_or_default().hash(&mut hasher);
    }
    let version = if files.is_empty() { "dev".to_string() } else { format!("{:012x}", hasher.finish() & 0xffff_ffff_ffff) };
    println!("cargo:rustc-env=NG_ASSET_VERSION={version}");
}
