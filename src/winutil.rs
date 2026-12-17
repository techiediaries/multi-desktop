//! Small Win32 helpers shared by the tray app and the CLI.

use crate::desktop::{guid_string, DesktopApi};
use std::ffi::c_void;
use std::io::Write;
use std::path::PathBuf;
use windows::core::{BOOL, GUID, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowW, GetForegroundWindow, GetWindow, GetWindowLongW, GetWindowTextW, IsIconic,
    IsWindowVisible, SetForegroundWindow, GetClassNameW, GWL_EXSTYLE, GW_OWNER, WS_EX_TOOLWINDOW,
};

/// NUL-terminated UTF-16 for Win32 calls.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn reg_string(path: &str, value: &str, machine: bool) -> Option<String> {
    let root = if machine { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER };
    let (p, v) = (wide(path), wide(value));
    let mut buf = [0u16; 512];
    let mut size = (buf.len() * 2) as u32;
    let err = unsafe {
        RegGetValueW(
            root,
            PCWSTR(p.as_ptr()),
            PCWSTR(v.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut c_void),
            Some(&mut size),
        )
    };
    if err.is_err() {
        return None;
    }
    let len = (size as usize / 2).saturating_sub(1);
    Some(String::from_utf16_lossy(&buf[..len]))
}

/// The name given in Task View; Windows stores it only for renamed desktops.
pub fn desktop_name(id: &GUID) -> Option<String> {
    let path = format!(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops\Desktops\{}",
        guid_string(id)
    );
    reg_string(&path, "Name", false).filter(|s| !s.is_empty())
}

pub fn window_title(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

pub fn window_class(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// A window a person would call "an app window": visible, titled, not a
/// tool window, not owned, not the taskbar or the desktop.
pub fn is_app_window(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        if GetWindow(hwnd, GW_OWNER).map(|o| !o.0.is_null()).unwrap_or(false) {
            return false;
        }
        if (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32) & WS_EX_TOOLWINDOW.0 != 0 {
            return false;
        }
    }
    if window_title(hwnd).is_empty() {
        return false;
    }
    !matches!(
        window_class(hwnd).as_str(),
        "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Progman" | "WorkerW"
    )
}

/// All app windows, top of the Z-order first.
pub fn app_windows() -> Vec<HWND> {
    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
        let out = &mut *(lp.0 as *mut Vec<HWND>);
        if is_app_window(hwnd) {
            out.push(hwnd);
        }
        BOOL(1)
    }
    let mut out: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

pub fn foreground() -> HWND {
    unsafe { GetForegroundWindow() }
}

/// Before a switch: give focus to the taskbar (it is on every desktop), so
/// Windows does not flash the old window's button or pull us back.
pub fn focus_taskbar() {
    unsafe {
        if let Ok(tray) = FindWindowW(windows::core::w!("Shell_TrayWnd"), PCWSTR::null()) {
            let _ = SetForegroundWindow(tray);
        }
    }
}

/// After a switch: focus the top app window of the new desktop, like
/// Win+Ctrl+arrow does.
pub fn focus_top_window(api: &dyn DesktopApi) {
    if let Some(h) = app_windows()
        .into_iter()
        .find(|&h| unsafe { !IsIconic(h).as_bool() } && api.is_window_on_current(h))
    {
        unsafe {
            let _ = SetForegroundWindow(h);
        }
    }
}

/// `%APPDATA%\multi-desktop`, created on first use.
pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("multi-desktop");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Appends one line to `log.txt` (the tray app has no console).
pub fn log(msg: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(data_dir().join("log.txt")) {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "[{secs}] {msg}");
    }
}

/// The user's Desktop folder (follows a OneDrive or other redirection).
pub fn desktop_dir() -> PathBuf {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    unsafe {
        match SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None) {
            Ok(p) => {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as *const c_void));
                PathBuf::from(s)
            }
            Err(_) => std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default().join("Desktop"),
        }
    }
}

/// Root of the shortcut groups: the setting, or `Desktop\Groups`.
pub fn groups_root(setting: &str) -> PathBuf {
    if setting.trim().is_empty() {
        desktop_dir().join("Groups")
    } else {
        PathBuf::from(setting.trim())
    }
}
