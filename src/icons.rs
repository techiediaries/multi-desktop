//! Desktop icons per virtual desktop.
//!
//! Windows has one desktop folder for every virtual desktop, so the app
//! re-applies a mode on each switch:
//! - "show": as Windows was set when the app started,
//! - "hide_all": Explorer's own "Show desktop icons" switch, turned off,
//! - "hide_shortcuts": the user's .lnk/.url files get the Hidden attribute.
//!   The files it hid are listed in `hidden-shortcuts.json`, so they are
//!   always un-hidden again (on leaving that desktop, on quit, after a crash).

use crate::winutil::{data_dir, desktop_dir, wide};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{GetFileAttributesW, SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN, FILE_FLAGS_AND_ATTRIBUTES, INVALID_FILE_ATTRIBUTES};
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

/// Hides the shortcuts (.lnk, .url) of `desktop` that are not hidden yet,
/// and adds them to the record in `data`. Returns how many it hid.
pub fn hide_shortcuts_in(desktop: &Path, data: &Path) -> usize {
    let mut list: Vec<PathBuf> = std::fs::read_to_string(record_path(data))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let mut n = 0;
    for e in std::fs::read_dir(desktop).into_iter().flatten().flatten() {
        let p = e.path();
        let ext = p.extension().map(|x| x.to_string_lossy().to_ascii_lowercase());
        if !matches!(ext.as_deref(), Some("lnk") | Some("url")) {
            continue;
        }
        let Some(a) = attrs(&p) else { continue };
        if a & FILE_ATTRIBUTE_HIDDEN.0 != 0 {
            continue; // hidden by the user, or already by us
        }
        // Write the record first: a crash must never leave a file hidden
        // that the record does not know about.
        list.push(p.clone());
        if std::fs::write(record_path(data), serde_json::to_string_pretty(&list).unwrap_or_default()).is_err() {
            list.pop();
            break;
        }
        if set_hidden(&p, true) {
            n += 1;
        } else {
            list.pop();
        }
    }
    let _ = std::fs::write(record_path(data), serde_json::to_string_pretty(&list).unwrap_or_default());
    if n > 0 {
        refresh(desktop);
    }
    n
}

/// Un-hides every file the record lists, then deletes the record.
pub fn show_shortcuts_in(data: &Path) -> usize {
    let p = record_path(data);
    let Some(list) = std::fs::read_to_string(&p).ok().and_then(|s| serde_json::from_str::<Vec<PathBuf>>(&s).ok()) else {
        return 0;
    };
    let n = list.iter().filter(|f| set_hidden(f, false)).count();
    let _ = std::fs::remove_file(&p);
    let mut dirs: Vec<&Path> = list.iter().filter_map(|f| f.parent()).collect();
    dirs.dedup();
    for d in dirs {
        refresh(d);
    }
    n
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
pub fn apply(mode: &str, base_visible: bool) {
    let data = data_dir();
    if mode == "hide_all" {
        show_shortcuts_in(&data);
        if !base_path(&data).exists() {
            let _ = std::fs::write(base_path(&data), if base_visible { "1" } else { "0" });
        }
        set_icons_visible(false);
        return;
    }
    set_icons_visible(base_visible);
    let _ = std::fs::remove_file(base_path(&data));
    if mode == "hide_shortcuts" {
        hide_shortcuts_in(&desktop_dir(), &data);
    } else {
        show_shortcuts_in(&data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_only_shortcuts_and_restores_exactly_those() {
        let base = std::env::temp_dir().join(format!("mdesk-icons-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (desk, data) = (base.join("Desktop"), base.join("data"));
        std::fs::create_dir_all(&desk).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        for f in ["a.lnk", "b.url", "c.txt", "mine.lnk"] {
            std::fs::write(desk.join(f), "").unwrap();
        }
        set_hidden(&desk.join("mine.lnk"), true); // hidden by the user before
        let hidden = |f: &str| attrs(&desk.join(f)).unwrap() & FILE_ATTRIBUTE_HIDDEN.0 != 0;

        assert_eq!(hide_shortcuts_in(&desk, &data), 2);
        assert!(hidden("a.lnk") && hidden("b.url") && !hidden("c.txt"));
        assert_eq!(hide_shortcuts_in(&desk, &data), 0, "second call changes nothing");

        assert_eq!(show_shortcuts_in(&data), 2);
        assert!(!hidden("a.lnk") && !hidden("b.url"));
        assert!(hidden("mine.lnk"), "the user's own hidden file stays hidden");
        assert!(!record_path(&data).exists());
        assert_eq!(show_shortcuts_in(&data), 0);
        std::fs::remove_dir_all(&base).unwrap();
    }
}
