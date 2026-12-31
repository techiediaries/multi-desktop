//! Recent shortcuts for the tray menu:
//! - recently added: the newest shortcuts (.lnk, .url) on the desktop and
//!   in the groups folder, by the date the file was created;
//! - recently opened: the ones opened from Multi-Desktop's menus, kept in
//!   `recent-opened.json` in the data folder (newest first).

use std::path::{Path, PathBuf};

const FILE: &str = "recent-opened.json";
const KEEP: usize = 30;
const MAX_DEPTH: usize = 8;
const MAX_SEEN: usize = 3000;
const HIDDEN: u32 = 0x2;
const SYSTEM: u32 = 0x4;

fn is_shortcut(p: &Path) -> bool {
    let ext = p.extension().map(|x| x.to_string_lossy().to_ascii_lowercase());
    matches!(ext.as_deref(), Some("lnk") | Some("url"))
}

fn visible(md: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    md.file_attributes() & (HIDDEN | SYSTEM) == 0
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<(std::time::SystemTime, PathBuf)>, seen: &mut usize) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        *seen += 1;
        if *seen > MAX_SEEN {
            return;
        }
        let p = e.path();
        let Ok(md) = e.metadata() else { continue };
        if !visible(&md) {
            continue;
        }
        if md.is_dir() {
            if depth > 0 {
                walk(&p, depth - 1, out, seen);
            }
        } else if is_shortcut(&p) {
            let when = md.created().or_else(|_| md.modified()).unwrap_or(std::time::UNIX_EPOCH);
            out.push((when, p));
        }
    }
}

/// The `n` newest shortcuts: the top of `desktop`, and all of `groups`
/// (subfolders too). Hidden files are left out.
pub fn added(desktop: &Path, groups: &Path, n: usize) -> Vec<PathBuf> {
    let mut all = Vec::new();
    let mut seen = 0;
    walk(desktop, 0, &mut all, &mut seen);
    walk(groups, MAX_DEPTH, &mut all, &mut seen);
    all.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out: Vec<PathBuf> = Vec::new();
    for (_, p) in all {
        if !out.contains(&p) {
            out.push(p);
        }
        if out.len() == n {
            break;
        }
    }
    out
}

fn read(data: &Path) -> Vec<PathBuf> {
    std::fs::read_to_string(data.join(FILE))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Notes that `path` was opened (moves it to the top of the list).
pub fn record(data: &Path, path: &Path) {
    let mut list = read(data);
    list.retain(|p| p != path);
    list.insert(0, path.to_path_buf());
    list.truncate(KEEP);
    let _ = std::fs::create_dir_all(data);
    let _ = std::fs::write(data.join(FILE), serde_json::to_string_pretty(&list).unwrap_or_default());
}

/// The `n` last opened that still exist, newest first.
pub fn opened(data: &Path, n: usize) -> Vec<PathBuf> {
    read(data).into_iter().filter(|p| p.exists()).take(n).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_shortcuts_and_opened_list() {
        let base = std::env::temp_dir().join(format!("mdesk-recent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (desk, groups, data) = (base.join("Desktop"), base.join("Groups"), base.join("data"));
        std::fs::create_dir_all(groups.join("Work").join("Deep")).unwrap();
        std::fs::create_dir_all(&desk).unwrap();
        // Oldest first, a short pause so creation times differ.
        for p in [desk.join("old.lnk"), groups.join("Work").join("mid.url"), groups.join("Work").join("Deep").join("new.lnk")] {
            std::fs::write(&p, "").unwrap();
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        std::fs::write(desk.join("notes.txt"), "").unwrap(); // not a shortcut

        let names = |v: Vec<PathBuf>| v.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!(names(added(&desk, &groups, 10)), ["new.lnk", "mid.url", "old.lnk"]);
        assert_eq!(names(added(&desk, &groups, 2)), ["new.lnk", "mid.url"]);

        assert!(opened(&data, 5).is_empty());
        record(&data, &desk.join("old.lnk"));
        record(&data, &groups.join("Work").join("mid.url"));
        record(&data, &desk.join("old.lnk")); // again: back to the top
        record(&data, &base.join("gone.lnk")); // missing files are left out
        assert_eq!(names(opened(&data, 5)), ["old.lnk", "mid.url"]);
        std::fs::remove_dir_all(&base).unwrap();
    }
}
