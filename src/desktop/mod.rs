//! One interface for every Windows version (PLAN.md 8.1).
//!
//! The rest of the app only talks to `DesktopApi`. Each Windows family has
//! its own implementation (`win10` now, `win11` later); `open()` picks one
//! from the build number. Indexes are 0-based here; the UI and CLI show 1-based.

pub mod win10;

use crate::winutil;
use anyhow::{bail, Result};
use windows::core::GUID;
use windows::Win32::Foundation::HWND;

#[derive(Clone, Debug)]
pub struct DesktopInfo {
    pub index: usize,
    pub id: GUID,
    /// The name set in Task View, if any.
    pub name: Option<String>,
}

/// What this backend can do natively. Features Windows lacks are added by
/// the app; on a system that has them natively, the app uses the native one.
#[derive(Clone, Copy, Debug)]
pub struct Capabilities {
    pub rename: bool,
    pub pin: bool,
    pub native_wallpaper_per_desktop: bool,
    pub native_reorder: bool,
}

pub trait DesktopApi {
    fn backend_name(&self) -> &'static str;
    fn capabilities(&self) -> Capabilities;

    fn list(&self) -> Result<Vec<DesktopInfo>>;
    fn count(&self) -> Result<usize> {
        Ok(self.list()?.len())
    }
    fn current_index(&self) -> Result<usize>;
    fn switch_to(&self, index: usize) -> Result<()>;
    /// Creates a desktop at the end and returns its index.
    fn create(&self) -> Result<usize>;
    fn remove(&self, index: usize) -> Result<()>;
    fn rename(&self, index: usize, name: &str) -> Result<()>;

    fn move_window(&self, hwnd: HWND, index: usize) -> Result<()>;
    /// `None` when the window is pinned to all desktops or has no desktop.
    fn window_desktop(&self, hwnd: HWND) -> Result<Option<usize>>;
    fn is_window_pinned(&self, hwnd: HWND) -> Result<bool>;
    fn set_window_pinned(&self, hwnd: HWND, pinned: bool) -> Result<()>;
    /// True when the window is on the desktop shown now (documented API).
    fn is_window_on_current(&self, hwnd: HWND) -> bool;
}

/// Windows build number, e.g. 19045.
pub fn windows_build() -> u32 {
    winutil::reg_string(
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "CurrentBuild",
        true,
    )
    .and_then(|s| s.parse().ok())
    .unwrap_or(0)
}

/// Picks the implementation for this Windows build.
pub fn open() -> Result<Box<dyn DesktopApi>> {
    let build = windows_build();
    let forced = std::env::var("MULTI_DESKTOP_BACKEND").ok();
    match (forced.as_deref(), build) {
        (Some("win10"), _) | (None, 19041..=19045) => Ok(Box::new(win10::Win10Api::new()?)),
        (None, b) if b >= 22000 => bail!("Windows 11 (build {b}) is not supported yet"),
        (_, b) => bail!("Windows build {b} is not supported yet"),
    }
}

/// `{XXXXXXXX-XXXX-...}` as Windows writes it in the registry.
pub fn guid_string(g: &GUID) -> String {
    let d = g.data4;
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        g.data1, g.data2, g.data3, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]
    )
}
