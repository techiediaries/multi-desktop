//! Desktop icons per virtual desktop.
//!
//! Windows has one desktop folder for every virtual desktop, so the app
//! re-applies a mode on each switch:
//! - "show": as Windows was set when the app started,
//! - "hide_all": Explorer's own "Show desktop icons" switch, turned off,
//! - "hide_shortcuts": the user's .lnk/.url files get the Hidden attribute.
//!   The files it hid are listed in `hidden-shortcuts.json`, so they are
//!   always un-hidden again (on leaving that desktop, on quit, after a crash).
//!
//! Desktop items can also belong to some desktops only (`desktop_items` in
//! the settings): on the other desktops they are hidden the same way.

use crate::winutil::{data_dir, desktop_dir, wide};
use std::ffi::c_void;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{GetFileAttributesW, SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM, FILE_FLAGS_AND_ATTRIBUTES, INVALID_FILE_ATTRIBUTES};
use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_UPDATEDIR, SHCNF_PATHW};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, FindWindowExW, FindWindowW, IsWindowVisible, SendMessageW, WM_COMMAND};

pub const MODES: &[&str] = &["show", "hide_all", "hide_shortcuts"];

/// Explorer's "View > Show desktop icons" command.
const CMD_TOGGLE_DESKTOP_ICONS: usize = 0x7402;

/// The window that holds the desktop icons (under Progman, or a WorkerW
/// when a wallpaper slideshow is on).
fn defview() -> Option<HWND> {
    unsafe {
        let class = w!("SHELLDLL_DefView");
        if let Ok(progman) = FindWindowW(w!("Progman"), PCWSTR::null()) {
            if let Ok(dv) = FindWindowExW(Some(progman), None, class, PCWSTR::null()) {
                if !dv.0.is_null() {
                    return Some(dv);
                }
            }
        }
        unsafe extern "system" fn cb(h: HWND, lp: LPARAM) -> BOOL {
            let out = &mut *(lp.0 as *mut Option<HWND>);
            if let Ok(dv) = FindWindowExW(Some(h), None, w!("SHELLDLL_DefView"), PCWSTR::null()) {
                if !dv.0.is_null() {
                    *out = Some(dv);
                    return BOOL(0);
                }
            }
            BOOL(1)
        }
        let mut found: Option<HWND> = None;
        let _ = EnumWindows(Some(cb), LPARAM(&mut found as *mut _ as isize));
        found
    }
}

/// Are desktop icons shown now? `None` if the desktop window is not found.
pub fn icons_visible() -> Option<bool> {
    let dv = defview()?;
    let lv = unsafe { FindWindowExW(Some(dv), None, w!("SysListView32"), PCWSTR::null()).ok()? };
    Some(unsafe { IsWindowVisible(lv).as_bool() })
}

/// Turns Explorer's "Show desktop icons" on or off (only if it differs).
pub fn set_icons_visible(on: bool) {
    if icons_visible() == Some(!on) {
        if let Some(dv) = defview() {
            unsafe {
                SendMessageW(dv, WM_COMMAND, Some(WPARAM(CMD_TOGGLE_DESKTOP_ICONS)), Some(LPARAM(0)));
            }
        }
    }
}

fn record_path(data: &Path) -> PathBuf {
    data.join("hidden-shortcuts.json")
}

fn attrs(p: &Path) -> Option<u32> {
    let w = wide(&p.to_string_lossy());
    let a = unsafe { GetFileAttributesW(PCWSTR(w.as_ptr())) };
    (a != INVALID_FILE_ATTRIBUTES).then_some(a)
}

fn set_hidden(p: &Path, hidden: bool) -> bool {
    let Some(a) = attrs(p) else { return false };
    let new = if hidden { a | FILE_ATTRIBUTE_HIDDEN.0 } else { a & !FILE_ATTRIBUTE_HIDDEN.0 };
    let w = wide(&p.to_string_lossy());
    unsafe { SetFileAttributesW(PCWSTR(w.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(new)).is_ok() }
}

fn refresh(dir: &Path) {
    let w = wide(&dir.to_string_lossy());
    unsafe { SHChangeNotify(SHCNE_UPDATEDIR, SHCNF_PATHW, Some(w.as_ptr() as *const c_void), None) };
}

fn read_record(data: &Path) -> Vec<PathBuf> {
    std::fs::read_to_string(record_path(data))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn write_record(data: &Path, list: &[PathBuf]) -> bool {
    if list.is_empty() {
        let _ = std::fs::remove_file(record_path(data));
        return true;
    }
    std::fs::write(record_path(data), serde_json::to_string_pretty(list).unwrap_or_default()).is_ok()
}

/// The shortcuts (.lnk, .url) of a desktop folder.
fn shortcuts(desktop: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(desktop)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let ext = p.extension().map(|x| x.to_string_lossy().to_ascii_lowercase());
            matches!(ext.as_deref(), Some("lnk") | Some("url"))
        })
        .collect()
}

/// Makes the files hidden by the app exactly `want`: un-hides the ones it
/// hid before that are not wanted any more, hides the wanted ones. A file
/// the user hid themselves is never touched. The record in `data` is
/// written before each file is hidden, so a crash never leaves a file
/// hidden that the record does not know about. Returns (hidden, shown).
pub fn sync_hidden(want: &[PathBuf], data: &Path) -> (usize, usize) {
    let mut list = read_record(data);
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut shown = 0;
    list.retain(|f| {
        if want.contains(f) {
            return true;
        }
        if attrs(f).is_none() {
            return false; // gone (deleted or renamed)
        }
        if set_hidden(f, false) {
            shown += 1;
            dirs.extend(f.parent().map(Path::to_path_buf));
            false
        } else {
            true
        }
    });
    let mut hidden = 0;
    if write_record(data, &list) {
        for p in want {
            if list.contains(p) {
                continue;
            }
            let Some(a) = attrs(p) else { continue };
            if a & FILE_ATTRIBUTE_HIDDEN.0 != 0 {
                continue; // hidden by the user
            }
            list.push(p.clone());
            if !write_record(data, &list) {
                list.pop();
                break;
            }
            if set_hidden(p, true) {
                hidden += 1;
                dirs.extend(p.parent().map(Path::to_path_buf));
            } else {
                list.pop();
            }
        }
        write_record(data, &list);
    }
    dirs.sort();
    dirs.dedup();
    for d in dirs {
        refresh(&d);
    }
    (hidden, shown)
}

/// Items kept for some desktops only: those of `items` (name on the desktop
/// → desktop ids) that do not belong to `current`. Ids of desktops that no
/// longer exist are ignored, so an item never stays hidden everywhere.
pub fn elsewhere(desktop: &Path, items: &BTreeMap<String, Vec<String>>, current: &str, existing: &[String]) -> Vec<PathBuf> {
    items
        .iter()
        .filter(|(name, _)| Path::new(name.as_str()).file_name().map(|f| f == name.as_str()).unwrap_or(false))
        .filter_map(|(name, ids)| {
            let live: Vec<&String> = ids.iter().filter(|i| existing.contains(i)).collect();
            if live.is_empty() || live.iter().any(|i| i.as_str() == current) {
                return None;
            }
            Some(desktop.join(name))
        })
        .collect()
}

/// What can be given to desktops: the items of the desktop folder (name,
/// is a folder), A–Z, without the ones the user hid and Windows' own files.
pub fn desktop_items(desktop: &Path, data: &Path) -> Vec<(String, bool)> {
    let ours = read_record(data);
    let mut v: Vec<(String, bool)> = std::fs::read_dir(desktop)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            let a = attrs(&p)?;
            if a & FILE_ATTRIBUTE_SYSTEM.0 != 0 || name.eq_ignore_ascii_case("desktop.ini") {
                return None;
            }
            if a & FILE_ATTRIBUTE_HIDDEN.0 != 0 && !ours.contains(&p) {
                return None;
            }
            Some((name, p.is_dir()))
        })
        .collect();
    v.sort_by_key(|(n, _)| n.to_lowercase());
    v
}

fn base_path(data: &Path) -> PathBuf {
    data.join("icons-base.txt")
}

/// The user's own "Show desktop icons" setting. While the app hides the
/// icons it is kept in a file, so a crash cannot turn "hidden" into the
/// normal setting.
pub fn base_visible_at_start() -> bool {
    match std::fs::read_to_string(base_path(&data_dir())) {
        Ok(s) => s.trim() != "0",
        Err(_) => icons_visible().unwrap_or(true),
    }
}

/// Puts a mode in place. `base_visible`: the user's own setting.
/// `elsewhere`: the items that belong to other desktops (hidden here).
pub fn apply(mode: &str, base_visible: bool, elsewhere: &[PathBuf]) {
    let data = data_dir();
    if mode == "hide_all" {
        sync_hidden(elsewhere, &data);
        if !base_path(&data).exists() {
            let _ = std::fs::write(base_path(&data), if base_visible { "1" } else { "0" });
        }
        set_icons_visible(false);
        return;
    }
    set_icons_visible(base_visible);
    let _ = std::fs::remove_file(base_path(&data));
    let mut want = elsewhere.to_vec();
    if mode == "hide_shortcuts" {
        for p in shortcuts(&desktop_dir()) {
            if !want.contains(&p) {
                want.push(p);
            }
        }
    }
    sync_hidden(&want, &data);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("mdesk-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (desk, data) = (base.join("Desktop"), base.join("data"));
        std::fs::create_dir_all(&desk).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        (base, desk, data)
    }

    #[test]
    fn hides_only_shortcuts_and_restores_exactly_those() {
        let (base, desk, data) = temp("icons");
        for f in ["a.lnk", "b.url", "c.txt", "mine.lnk"] {
            std::fs::write(desk.join(f), "").unwrap();
        }
        set_hidden(&desk.join("mine.lnk"), true); // hidden by the user before
        let hidden = |f: &str| attrs(&desk.join(f)).unwrap() & FILE_ATTRIBUTE_HIDDEN.0 != 0;

        assert_eq!(sync_hidden(&shortcuts(&desk), &data), (2, 0));
        assert!(hidden("a.lnk") && hidden("b.url") && !hidden("c.txt"));
        assert_eq!(sync_hidden(&shortcuts(&desk), &data), (0, 0), "second call changes nothing");
        assert_eq!(desktop_items(&desk, &data).len(), 3, "ours are listed, the user's hidden one is not");

        // Only b.url wanted now: a.lnk comes back.
        assert_eq!(sync_hidden(&[desk.join("b.url")], &data), (0, 1));
        assert!(!hidden("a.lnk") && hidden("b.url"));

        assert_eq!(sync_hidden(&[], &data), (0, 1));
        assert!(!hidden("a.lnk") && !hidden("b.url"));
        assert!(hidden("mine.lnk"), "the user's own hidden file stays hidden");
        assert!(!record_path(&data).exists());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn items_of_other_desktops() {
        let desk = Path::new("D");
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut items = BTreeMap::new();
        items.insert("work.lnk".to_string(), ids(&["A"]));
        items.insert("games".to_string(), ids(&["B", "C"]));
        items.insert("old.lnk".to_string(), ids(&["GONE"]));
        items.insert("all.lnk".to_string(), ids(&[]));
        items.insert("..\\x.lnk".to_string(), ids(&["B"]));
        let existing = ids(&["A", "B", "C"]);
        assert_eq!(elsewhere(desk, &items, "A", &existing), vec![desk.join("games")]);
        assert_eq!(elsewhere(desk, &items, "C", &existing), vec![desk.join("work.lnk")]);
        let none: Vec<PathBuf> = vec![];
        assert_eq!(elsewhere(desk, &items, "X", &[]), none, "no live desktop: shown everywhere");
    }
}
