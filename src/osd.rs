//! On-screen label shown for a moment when the desktop changes.
//!
//! The window is created fresh each time: a new window always opens on the
//! desktop shown now, so it never stays behind on the old one.

use crate::icon;
use std::cell::{Cell, RefCell};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("MultiDesktopOsd");

thread_local! {
    static TEXT: RefCell<Vec<u16>> = RefCell::new(Vec::new());
    static ACCENT: Cell<u32> = Cell::new(0x2563EB);
    static CURRENT: Cell<HWND> = Cell::new(HWND::default());
    static REGISTERED: Cell<bool> = Cell::new(false);
}

fn rgb(c: u32) -> COLORREF {
    // 0xRRGGBB → COLORREF (0x00BBGGRR)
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

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let bg = CreateSolidBrush(rgb(0x1F1F1F));
            FillRect(dc, &rc, bg);
            let _ = DeleteObject(bg.into());
            let bar = CreateSolidBrush(rgb(ACCENT.get()));
            FillRect(dc, &RECT { right: scale(8), ..rc }, bar);
            let _ = DeleteObject(bar.into());
            let f = icon::font(-scale(30), 600);
            let old = SelectObject(dc, f.into());
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, rgb(0xFFFFFF));
            rc.left += scale(8);
            TEXT.with(|t| {
                let mut t = t.borrow().clone();
                DrawTextW(dc, &mut t, &mut rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
            });
            SelectObject(dc, old);
            let _ = DeleteObject(f.into());
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_TIMER => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_NCHITTEST => LRESULT(-1), // HTTRANSPARENT: clicks go through
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

pub fn show(text: &str, accent: u32, ms: u32) {
    hide();
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else { return };
        if !REGISTERED.get() {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: module.into(),
                lpszClassName: CLASS,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassW(&wc);
            REGISTERED.set(true);
        }
        let wtext: Vec<u16> = text.encode_utf16().collect();

        // Size from the text.
        let dc = GetDC(None);
        let f = icon::font(-scale(30), 600);
        let old = SelectObject(dc, f.into());
        let mut sz = SIZE::default();
        let _ = GetTextExtentPoint32W(dc, &wtext, &mut sz);
        SelectObject(dc, old);
        let _ = DeleteObject(f.into());
        ReleaseDC(None, dc);

        TEXT.with(|t| *t.borrow_mut() = wtext);
        ACCENT.set(accent);
        let (w, h) = (sz.cx + scale(8) + scale(64), sz.cy + scale(36));
        let mut work = RECT::default();
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        let x = work.left + (work.right - work.left - w) / 2;
        let y = work.top + (work.bottom - work.top - h) / 2;

        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
            CLASS,
            w!(""),
            WS_POPUP,
            x,
            y,
            w,
            h,
            None,
            None,
            Some(module.into()),
            None,
        ) else {
            return;
        };
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 235, LWA_ALPHA);
        let r = scale(14);
        SetWindowRgn(hwnd, Some(CreateRoundRectRgn(0, 0, w + 1, h + 1, r, r)), false);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(Some(hwnd), 1, ms, None);
        CURRENT.set(hwnd);
    }
}

pub fn hide() {
    let h = CURRENT.replace(HWND::default());
    if !h.0.is_null() {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}
