//! Shortcut groups (PLAN.md section 10): what a group folder shows.
//! Real folders on disk; this only reads them.

use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

const HIDDEN: u32 = 0x2;
const SYSTEM: u32 = 0x4;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    pub label: String,
    pub is_dir: bool,
}

/// Shown name: no `.lnk` / `.url` extension (Explorer hides them too).
pub fn label(path: &Path) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
    match ext.as_deref() {
        Some("lnk") | Some("url") => path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or(name),
        _ => name,
    }
}

/// A folder's visible items: folders first, then files, each A→Z ignoring
/// case. Hidden and system files (desktop.ini…) are left out.
pub fn entries(dir: &Path) -> Vec<Entry> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<Entry> = rd
        .flatten()
        .filter_map(|e| {
            let md = e.metadata().ok()?;
            if md.file_attributes() & (HIDDEN | SYSTEM) != 0 {
                return None;
            }
            let path = e.path();
            Some(Entry { label: label(&path), is_dir: md.is_dir(), path })
        })
        .collect();
    out.sort_by_key(|e| (!e.is_dir, e.label.to_lowercase()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_first_then_files_without_shortcut_extensions() {
        let root = std::env::temp_dir().join(format!("mdesk-groups-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("web")).unwrap();
        std::fs::create_dir_all(root.join("Apps")).unwrap();
        for f in ["zed.lnk", "Bank.url", "notes.txt"] {
            std::fs::write(root.join(f), b"").unwrap();
        }
        let got: Vec<(String, bool)> = entries(&root).into_iter().map(|e| (e.label, e.is_dir)).collect();
        assert_eq!(
            got,
            vec![
                ("Apps".into(), true),
                ("web".into(), true),
                ("Bank".into(), false),
                ("notes.txt".into(), false),
                ("zed".into(), false),
            ]
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn missing_folder_is_empty() {
        assert!(entries(Path::new(r"C:\no\such\folder\here")).is_empty());
    }
}
