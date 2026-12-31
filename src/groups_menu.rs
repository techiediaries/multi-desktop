//! The shortcut groups as a cascading Win32 menu (PLAN.md G1): subfolders
//! are submenus, items carry the file's own icon, and every level starts
//! with "Open this folder".

use mdcore::groups::{entries, label};
use mdcore::i18n::I18n;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON};
use windows::Win32::UI::WindowsAndMessaging::*;

const MAX_DEPTH: usize = 8;
const MAX_ITEMS: usize = 1500;

/// Owns what the menu points to (paths by command id, icon bitmaps):
/// keep it alive until the menu is closed.
pub struct GroupsMenu {
    first_id: usize,
    paths: Vec<PathBuf>,
    bitmaps: Vec<HBITMAP>,
}

impl Drop for GroupsMenu {
    fn drop(&mut self) {
        for b in self.bitmaps.drain(..) {
            unsafe {
                let _ = DeleteObject(b.into());
            }
        }
    }
}

/// The file's small shell icon as a 32-bit premultiplied bitmap (what
/// menus draw with alpha).
fn icon_bitmap(path: &Path) -> Option<HBITMAP> {
    unsafe {
        let w = mdcore::winutil::wide(&path.to_string_lossy());
        let mut sfi = SHFILEINFOW::default();
        let r = SHGetFileInfoW(
            PCWSTR(w.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_SMALLICON,
        );
        if r == 0 || sfi.hIcon.is_invalid() {
            return None;
        }
        let size = GetSystemMetrics(SM_CXSMICON);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let dc = CreateCompatibleDC(None);
        let mut bits = null_mut();
        let bmp = CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok();
        if let Some(b) = bmp {
            let old = SelectObject(dc, b.into());
            let _ = DrawIconEx(dc, 0, 0, sfi.hIcon, size, size, 0, None, DI_NORMAL);
            SelectObject(dc, old);
        }
        let _ = DeleteDC(dc);
        let _ = DestroyIcon(sfi.hIcon);
        bmp
    }
}

/// `&` would underline the next letter in a menu.
fn menu_text(s: &str) -> Vec<u16> {
    mdcore::winutil::wide(&s.replace('&', "&&"))
}

impl GroupsMenu {
    /// Builds the menu for `root` (created if missing). Command ids start at
    /// `first_id`.
    pub fn build(root: &Path, first_id: usize, tr: &I18n) -> Option<(HMENU, GroupsMenu)> {
        let _ = std::fs::create_dir_all(root);
        let mut g = GroupsMenu { first_id, paths: Vec::new(), bitmaps: Vec::new() };
        let menu = unsafe { CreatePopupMenu().ok()? };
        g.fill(menu, root, 0, tr);
        Some((menu, g))
    }

    /// The file or folder a menu command opens.
    pub fn path_for(&self, id: usize) -> Option<&PathBuf> {
        id.checked_sub(self.first_id).and_then(|i| self.paths.get(i))
    }

    fn add(&mut self, menu: HMENU, text: &str, icon_of: Option<&Path>, id: usize, sub: Option<HMENU>, gray: bool) {
        let mut t = menu_text(text);
        let mut mii = MENUITEMINFOW {
            cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_STRING | MIIM_ID | MIIM_STATE,
            wID: id as u32,
            dwTypeData: windows::core::PWSTR(t.as_mut_ptr()),
            fState: if gray { MFS_DISABLED } else { MFS_ENABLED },
            ..Default::default()
        };
        if let Some(s) = sub {
            mii.fMask |= MIIM_SUBMENU;
            mii.hSubMenu = s;
        }
        if let Some(b) = icon_of.and_then(icon_bitmap) {
            mii.fMask |= MIIM_BITMAP;
            mii.hbmpItem = b;
            self.bitmaps.push(b);
        }
        unsafe {
            let n = GetMenuItemCount(Some(menu)).max(0) as u32;
            let _ = InsertMenuItemW(menu, n, true, &mii);
        }
    }

    /// A grey header, then `files` with their icons (or a grey `empty`
    /// line). For the recent lists; ids continue those of the groups.
    pub fn add_list(&mut self, menu: HMENU, header: &str, files: &[PathBuf], empty: &str) {
        self.add(menu, header, None, 0, None, true);
        if files.is_empty() {
            self.add(menu, empty, None, 0, None, true);
        }
        for p in files {
            let id = self.command_for(p.clone());
            self.add(menu, &format!("    {}", label(p)), Some(p), id, None, false);
        }
    }

    fn command_for(&mut self, path: PathBuf) -> usize {
        self.paths.push(path);
        self.first_id + self.paths.len() - 1
    }

    fn fill(&mut self, menu: HMENU, dir: &Path, depth: usize, tr: &I18n) {
        let id = self.command_for(dir.to_path_buf());
        self.add(menu, &tr.t("menu.open_folder", &[("name", &label(dir))]), Some(dir), id, None, false);
        unsafe {
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        }
        let items = entries(dir);
        if items.is_empty() {
            self.add(menu, &tr.t("menu.empty", &[]), None, 0, None, true);
        }
        for e in items {
            if self.paths.len() >= MAX_ITEMS {
                self.add(menu, &tr.t("menu.too_many", &[]), None, 0, None, true);
                return;
            }
            if e.is_dir && depth < MAX_DEPTH {
                let Ok(sub) = (unsafe { CreatePopupMenu() }) else { continue };
                self.fill(sub, &e.path, depth + 1, tr);
                self.add(menu, &e.label, Some(&e.path), 0, Some(sub), false);
            } else {
                let id = self.command_for(e.path.clone());
                self.add(menu, &e.label, Some(&e.path), id, None, false);
            }
        }
    }
}
