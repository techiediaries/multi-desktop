//! Search box for shortcuts (Win+Alt+Space): a small panel at the top
//! middle of the screen. Type, and the matching shortcuts show with their
//! icons; ↑ ↓ choose, Enter or a click opens, Esc or a click elsewhere
//! closes. Made fresh each time, like the label, so it opens on the
//! desktop shown now.

use crate::icon;
use mdcore::search::{rank, Item};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_DOWN, VK_ESCAPE, VK_NEXT, VK_PRIOR, VK_RETURN, VK_UP};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass, SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_SELECTED};
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("MultiDesktopLauncher");
const ROWS: usize = 8;
const ID_EDIT: usize = 1;
const ID_LIST: usize = 2;
// Colors, 0xRRGGBB.
const BG: u32 = 0x1F1F1F;
const FIELD: u32 = 0x2B2B2B;
const TEXT: u32 = 0xFFFFFF;
const DIM: u32 = 0x9A9A9A;

/// Texts the panel shows (already translated).
pub struct Texts {
    pub placeholder: String,
    pub hint: String,
    pub none: String,
}

struct State {
    hwnd: HWND,
    edit: HWND,
    list: HWND,
    items: Vec<Item>,
    recent: Vec<PathBuf>,
    shown: Vec<usize>,
    icons: HashMap<PathBuf, HICON>,
    accent: u32,
    texts: Texts,
    big: HFONT,
    small: HFONT,
    field: HFONT,
    brushes: [HBRUSH; 2],
    on_open: fn(&std::path::Path),
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn rgb(c: u32) -> COLORREF {
    COLORREF(((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF))
}

fn scale(px: i32) -> i32 {
    unsafe {
        let dc = GetDC(None);
        let dpi = GetDeviceCaps(Some(dc), LOGPIXELSY);
        ReleaseDC(None, dc);
        px * dpi / 96
    }
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.as_mut().map(f)))
}

fn icon_of(st: &mut State, p: &PathBuf) -> HICON {
    if let Some(h) = st.icons.get(p) {
        return *h;
    }
    let w = mdcore::winutil::wide(&p.to_string_lossy());
    let mut sfi = SHFILEINFOW::default();
    unsafe {
        SHGetFileInfoW(
            PCWSTR(w.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_SMALLICON,
        );
    }
    st.icons.insert(p.clone(), sfi.hIcon);
    sfi.hIcon
}

/// Fills the list for the text typed now.
fn refilter(st: &mut State) {
    let len = unsafe { GetWindowTextLengthW(st.edit) } as usize;
    let mut buf = vec![0u16; len + 1];
    unsafe { GetWindowTextW(st.edit, &mut buf) };
    let q = String::from_utf16_lossy(&buf[..len]);
    let hits = rank(&st.items, &q, &st.recent, ROWS);
    st.shown = hits.iter().map(|h| st.items.iter().position(|i| std::ptr::eq(i, *h)).unwrap_or(0)).collect();
    unsafe {
        SendMessageW(st.list, LB_RESETCONTENT, None, None);
        for _ in &st.shown {
            SendMessageW(st.list, LB_ADDSTRING, None, Some(LPARAM(0)));
        }
        if !st.shown.is_empty() {
            SendMessageW(st.list, LB_SETCURSEL, Some(WPARAM(0)), None);
        }
        // The list asked for its rows while the state was borrowed (they
        // stayed blank): paint again once this returns.
        let _ = InvalidateRect(Some(st.list), None, true);
        let _ = InvalidateRect(Some(st.hwnd), None, true);
    }
}

fn selected(st: &State) -> Option<PathBuf> {
    let i = unsafe { SendMessageW(st.list, LB_GETCURSEL, None, None) }.0;
    (i >= 0).then(|| st.shown.get(i as usize).map(|&k| st.items[k].path.clone())).flatten()
}

fn move_selection(st: &State, by: isize) {
    let n = st.shown.len() as isize;
    if n == 0 {
        return;
    }
    let cur = unsafe { SendMessageW(st.list, LB_GETCURSEL, None, None) }.0.max(0);
    let next = (cur + by).clamp(0, n - 1);
    unsafe {
        SendMessageW(st.list, LB_SETCURSEL, Some(WPARAM(next as usize)), None);
        let _ = InvalidateRect(Some(st.list), None, true);
    }
}

/// Opens the chosen shortcut and closes the panel.
fn open_selected() {
    let chosen = with(|st| (selected(st), st.on_open, st.hwnd));
    if let Some((Some(p), on_open, hwnd)) = chosen {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        on_open(&p);
    }
}

fn close() {
    if let Some(h) = with(|st| st.hwnd) {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

/// The typing field: ↑ ↓ PgUp PgDn move in the list, Enter opens, Esc closes.
unsafe extern "system" fn edit_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    match msg {
        WM_KEYDOWN => {
            let key = wp.0 as u16;
            let by = match key {
                k if k == VK_DOWN.0 => 1,
                k if k == VK_UP.0 => -1,
                k if k == VK_NEXT.0 => ROWS as isize,
                k if k == VK_PRIOR.0 => -(ROWS as isize),
                k if k == VK_RETURN.0 => {
                    open_selected();
                    return LRESULT(0);
                }
                k if k == VK_ESCAPE.0 => {
                    close();
                    return LRESULT(0);
                }
                _ => 0,
            };
            if by != 0 {
                with(|st| move_selection(st, by));
                return LRESULT(0);
            }
        }
        // No beep for Enter and Esc.
        WM_CHAR if wp.0 == 13 || wp.0 == 27 => return LRESULT(0),
        // Grey "Type a shortcut name…" while the field is empty (Windows'
        // own cue banner needs common controls 6, which this app does not load).
        WM_PAINT if GetWindowTextLengthW(h) == 0 => {
            let r = DefSubclassProc(h, msg, wp, lp);
            if let Some((text, font)) = with(|st| (st.texts.placeholder.clone(), st.field)) {
                let dc = GetDC(Some(h));
                let old = SelectObject(dc, font.into());
                SetBkMode(dc, TRANSPARENT);
                SetTextColor(dc, rgb(DIM));
                let mut rc = RECT::default();
                let _ = GetClientRect(h, &mut rc);
                rc.left += scale(4);
                let mut t: Vec<u16> = text.encode_utf16().collect();
                DrawTextW(dc, &mut t, &mut rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
                SelectObject(dc, old);
                ReleaseDC(Some(h), dc);
            }
            return r;
        }
        _ => {}
    }
    DefSubclassProc(h, msg, wp, lp)
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let (id, code) = (wp.0 & 0xFFFF, (wp.0 >> 16) as u32);
            if id == ID_EDIT && code == EN_CHANGE {
                with(refilter);
                // Show or hide the grey placeholder.
                if let Some(e) = with(|st| st.edit) {
                    let _ = InvalidateRect(Some(e), None, true);
                }
            } else if id == ID_LIST && code == LBN_SELCHANGE {
                // A click on a row opens it (the keys move the selection
                // without this notification).
                open_selected();
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE {
                // A click elsewhere: close (after this message).
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let dc = HDC(wp.0 as *mut _);
            SetTextColor(dc, rgb(TEXT));
            SetBkColor(dc, rgb(FIELD));
            let b = with(|st| st.brushes[1]).unwrap_or_default();
            LRESULT(b.0 as isize)
        }
        WM_MEASUREITEM => {
            let mi = &mut *(lp.0 as *mut MEASUREITEMSTRUCT);
            mi.itemHeight = scale(34) as u32;
            LRESULT(1)
        }
        WM_DRAWITEM => {
            let di = &*(lp.0 as *const DRAWITEMSTRUCT);
            with(|st| {
                let Some(&k) = st.shown.get(di.itemID as usize) else { return };
                let (path, label) = (st.items[k].path.clone(), st.items[k].label.clone());
                let sel = di.itemState.0 & ODS_SELECTED.0 != 0;
                let bg = CreateSolidBrush(rgb(if sel { st.accent } else { FIELD }));
                FillRect(di.hDC, &di.rcItem, bg);
                let _ = DeleteObject(bg.into());
                let size = scale(20);
                let y = di.rcItem.top + (di.rcItem.bottom - di.rcItem.top - size) / 2;
                let ic = icon_of(st, &path);
                if !ic.is_invalid() {
                    let _ = DrawIconEx(di.hDC, di.rcItem.left + scale(12), y, ic, size, size, 0, None, DI_NORMAL);
                }
                SetBkMode(di.hDC, TRANSPARENT);
                let old = SelectObject(di.hDC, st.big.into());
                SetTextColor(di.hDC, rgb(TEXT));
                let mut rc = RECT { left: di.rcItem.left + scale(44), right: di.rcItem.right - scale(150), ..di.rcItem };
                let mut t: Vec<u16> = label.encode_utf16().collect();
                DrawTextW(di.hDC, &mut t, &mut rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
                // Where it is, small and dim on the right.
                SelectObject(di.hDC, st.small.into());
                SetTextColor(di.hDC, rgb(if sel { TEXT } else { DIM }));
                let place = path.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let mut t: Vec<u16> = place.encode_utf16().collect();
                let mut rc = RECT { left: di.rcItem.right - scale(145), right: di.rcItem.right - scale(10), ..di.rcItem };
                DrawTextW(di.hDC, &mut t, &mut rc, DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
                SelectObject(di.hDC, old);
            });
            LRESULT(1)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            with(|st| {
                FillRect(dc, &rc, st.brushes[0]);
                let bar = CreateSolidBrush(rgb(st.accent));
                FillRect(dc, &RECT { bottom: rc.top + scale(4), ..rc }, bar);
                let _ = DeleteObject(bar.into());
                // The hint line at the bottom (or "no match").
                let text = if st.shown.is_empty() { &st.texts.none } else { &st.texts.hint };
                let old = SelectObject(dc, st.small.into());
                SetBkMode(dc, TRANSPARENT);
                SetTextColor(dc, rgb(DIM));
                let mut t: Vec<u16> = text.encode_utf16().collect();
                let mut hr = RECT { left: rc.left + scale(16), right: rc.right - scale(16), top: rc.bottom - scale(30), bottom: rc.bottom };
                DrawTextW(dc, &mut t, &mut hr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
                SelectObject(dc, old);
            });
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            if let Some(Some(st)) = STATE.with(|s| s.try_borrow_mut().ok().map(|mut s| s.take())) {
                for (_, h) in st.icons {
                    if !h.is_invalid() {
                        let _ = DestroyIcon(h);
                    }
                }
                let _ = DeleteObject(st.big.into());
                let _ = DeleteObject(st.small.into());
                let _ = DeleteObject(st.field.into());
                for b in st.brushes {
                    let _ = DeleteObject(b.into());
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Is the panel open?
pub fn is_open() -> bool {
    STATE.with(|s| s.try_borrow().map(|s| s.is_some()).unwrap_or(true))
}

/// Shows the panel (or closes it if it is open: the shortcut toggles).
/// `items`: what it can open; `recent`: opened lately, newest first;
/// `on_open`: called with the chosen path after the panel closed.
pub fn show(items: Vec<Item>, recent: Vec<PathBuf>, accent: u32, texts: Texts, on_open: fn(&std::path::Path)) {
    if STATE.with(|s| s.borrow().is_some()) {
        close();
        return;
    }
    unsafe {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: inst.into(),
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc); // fails harmlessly when already registered

        // Top middle of the screen the mouse is on.
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let wa = mi.rcWork;
        let (pad, field_h, row_h, hint_h) = (scale(12), scale(44), scale(34), scale(30));
        let width = scale(640).min(wa.right - wa.left - scale(40));
        let height = scale(4) + pad + field_h + pad + row_h * ROWS as i32 + hint_h;
        let x = wa.left + (wa.right - wa.left - width) / 2;
        let y = wa.top + (wa.bottom - wa.top) / 5;

        let hwnd = match CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            CLASS,
            w!("Multi-Desktop"),
            WS_POPUP | WS_BORDER,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(inst.into()),
            None,
        ) {
            Ok(h) => h,
            Err(_) => return,
        };
        let big = icon::font(-scale(17), 400);
        let small = icon::font(-scale(13), 400);
        let edit = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            pad + scale(8),
            scale(4) + pad + scale(10),
            width - 2 * pad - scale(16),
            field_h - scale(20),
            Some(hwnd),
            Some(HMENU(ID_EDIT as *mut _)),
            Some(inst.into()),
            None,
        )
        .unwrap_or_default();
        let list = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("LISTBOX"),
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE((LBS_OWNERDRAWFIXED | LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32),
            pad,
            scale(4) + pad + field_h + pad,
            width - 2 * pad,
            row_h * ROWS as i32,
            Some(hwnd),
            Some(HMENU(ID_LIST as *mut _)),
            Some(inst.into()),
            None,
        )
        .unwrap_or_default();
        let field = icon::font(-scale(20), 400);
        SendMessageW(edit, WM_SETFONT, Some(WPARAM(field.0 as usize)), Some(LPARAM(1)));
        let _ = SetWindowSubclass(edit, Some(edit_proc), 1, 0);

        STATE.with(|s| {
            *s.borrow_mut() = Some(State {
                hwnd,
                edit,
                list,
                items,
                recent,
                shown: Vec::new(),
                icons: HashMap::new(),
                accent,
                texts,
                big,
                small,
                field,
                brushes: [CreateSolidBrush(rgb(BG)), CreateSolidBrush(rgb(FIELD))],
                on_open,
            })
        });
        with(refilter);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(edit));
    }
}
