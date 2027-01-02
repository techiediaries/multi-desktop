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

#[link(name = "dwmapi")]
extern "system" {
    fn DwmGetWindowAttribute(hwnd: HWND, attr: u32, value: *mut c_void, size: u32) -> i32;
}

/// Hidden by its app or inherited (a suspended Store app's frame):
/// not a window a person sees. Windows on other desktops are hidden by
/// the shell instead, and count as real.
pub fn is_ghost(hwnd: HWND) -> bool {
    const DWMWA_CLOAKED: u32 = 14;
    const APP: u32 = 1;
    const INHERITED: u32 = 4;
    let mut v: u32 = 0;
    let hr = unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut v as *mut u32 as *mut c_void, 4) };
    hr >= 0 && v & (APP | INHERITED) != 0
}

/// The program file of a window's process (empty if Windows refuses).
pub fn window_exe(hwnd: HWND) -> PathBuf {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    let Ok(h) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else { return PathBuf::new() };
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len) }.is_ok();
    unsafe {
        let _ = CloseHandle(h);
    }
    if ok { PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])) } else { PathBuf::new() }
}

/// Brings a window up: restored if minimized, then in front.
pub fn activate(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_RESTORE};
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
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
/// The Run tab's own scripts folder, `%APPDATA%\multi-desktop\scripts`,
/// made (with a short read-me) the first time.
pub fn scripts_dir() -> PathBuf {
    let dir = data_dir().join("scripts");
    if !dir.exists() && std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(
            dir.join("READ ME.txt"),
            "Put your scripts here (.bat .cmd .ps1 .py .vbs .js .exe, or shortcuts .lnk).\r\n\
             They show in the Run tab of the search box (Win+Alt+Enter): type a few letters of the name,\r\n\
             add arguments after a space, Enter runs. Shift+Enter keeps the window open, Ctrl+Enter runs as administrator.\r\n",
        );
    }
    dir
}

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

fn known_folder(id: &GUID) -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const c_void));
        Some(PathBuf::from(s))
    }
}

/// The user's Desktop folder (follows a OneDrive or other redirection).
pub fn desktop_dir() -> PathBuf {
    known_folder(&windows::Win32::UI::Shell::FOLDERID_Desktop).unwrap_or_else(|| {
        std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default().join("Desktop")
    })
}

/// The shortcut that starts the app with Windows.
pub fn startup_link() -> PathBuf {
    known_folder(&windows::Win32::UI::Shell::FOLDERID_Startup).unwrap_or_default().join("Multi-Desktop.lnk")
}

pub fn startup_enabled() -> bool {
    startup_link().exists()
}

/// Adds or removes the Startup shortcut to `exe` (the tray app).
/// COM must be initialized on this thread.
pub fn set_startup(on: bool, exe: &std::path::Path) -> anyhow::Result<()> {
    let link = startup_link();
    if !on {
        if link.exists() {
            std::fs::remove_file(&link)?;
        }
        return Ok(());
    }
    write_shortcut(&link, exe)
}

/// Writes a .lnk at `link` that starts `exe` in its own folder.
pub fn write_shortcut(link: &std::path::Path, exe: &std::path::Path) -> anyhow::Result<()> {
    use windows::core::Interface;
    use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    let (target, dir, lnk) = (
        wide(&exe.to_string_lossy()),
        wide(&exe.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default()),
        wide(&link.to_string_lossy()),
    );
    let desc = wide("Multi-Desktop: virtual desktop shortcuts and groups");
    unsafe {
        let sl: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        sl.SetPath(PCWSTR(target.as_ptr()))?;
        sl.SetWorkingDirectory(PCWSTR(dir.as_ptr()))?;
        sl.SetDescription(PCWSTR(desc.as_ptr()))?;
        sl.cast::<IPersistFile>()?.Save(PCWSTR(lnk.as_ptr()), true)?;
    }
    Ok(())
}

/// Root of the shortcut groups: the setting, or `Desktop\Groups`.
/// Where the search box looks, in order (the first name found wins):
/// (folder, how deep). The desktop, the shared Public desktop, the groups,
/// then the Start menu (yours, then everyone's).
pub fn search_roots(groups_setting: &str) -> Vec<(PathBuf, usize)> {
    use windows::Win32::UI::Shell::{FOLDERID_CommonPrograms, FOLDERID_Programs, FOLDERID_PublicDesktop};
    let mut v = vec![(desktop_dir(), 0)];
    v.extend(known_folder(&FOLDERID_PublicDesktop).map(|p| (p, 0)));
    v.push((groups_root(groups_setting), 8));
    v.extend(known_folder(&FOLDERID_Programs).map(|p| (p, 8)));
    v.extend(known_folder(&FOLDERID_CommonPrograms).map(|p| (p, 8)));
    v
}

pub fn groups_root(setting: &str) -> PathBuf {
    if setting.trim().is_empty() {
        desktop_dir().join("Groups")
    } else {
        PathBuf::from(setting.trim())
    }
}

// ---- talking to the running tray app ----

pub const TRAY_CLASS: &str = "MultiDesktopMain";
/// Re-read config.json.
pub const WM_MD_RELOAD: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 3;
/// Release all shortcuts for a while (the settings window records one).
pub const WM_MD_PAUSE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 4;
/// Take the shortcuts back.
pub const WM_MD_RESUME: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 5;

pub fn tray_window() -> Option<HWND> {
    let class = wide(TRAY_CLASS);
    unsafe { FindWindowW(PCWSTR(class.as_ptr()), PCWSTR::null()).ok().filter(|h| !h.0.is_null()) }
}

/// Sends one of the WM_MD_* messages; false when the tray app is not running.
pub fn tell_tray(msg: u32) -> bool {
    use windows::Win32::Foundation::WPARAM;
    use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
    match tray_window() {
        Some(h) => unsafe { PostMessageW(Some(h), msg, WPARAM(0), LPARAM(0)).is_ok() },
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_shortcut_that_points_at_the_exe() {
        crate::init_com().unwrap();
        let dir = std::env::temp_dir().join(format!("mdesk-lnk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let link = dir.join("Test.lnk");
        let exe = std::env::current_exe().unwrap();
        write_shortcut(&link, &exe).unwrap();
        let bytes = std::fs::read(&link).unwrap();
        assert_eq!(&bytes[..4], &[0x4C, 0, 0, 0], "not a .lnk file");
        let target: Vec<u8> = exe.file_name().unwrap().to_string_lossy().bytes().collect();
        assert!(bytes.windows(target.len()).any(|w| w == target.as_slice()), "target missing");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
