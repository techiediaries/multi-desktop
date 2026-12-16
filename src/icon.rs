//! Tray icon drawn at run time: the desktop number (or initial) in white on
//! a rounded colored square, at the size Windows wants for this screen.

use anyhow::Result;
use std::ptr::null_mut;
use windows::core::BOOL;
use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, GetSystemMetrics, HICON, ICONINFO, SM_CXSMICON};

pub fn tray_size() -> i32 {
    unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16)
}

pub fn font(height: i32, weight: i32) -> HFONT {
    let mut lf = LOGFONTW { lfHeight: height, lfWeight: weight, lfQuality: ANTIALIASED_QUALITY, ..Default::default() };
    for (i, c) in "Segoe UI".encode_utf16().enumerate() {
        lf.lfFaceName[i] = c;
    }
    unsafe { CreateFontIndirectW(&lf) }
}

/// `bg` is 0xRRGGBB.
pub fn make(text: &str, bg: u32, size: i32) -> Result<HICON> {
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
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
        let mut bits = null_mut();
        let dib = CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
        let old = SelectObject(dc, dib.into());

        // White text on black: the gray level is the text coverage.
        let pct = if text.chars().count() > 1 { 64 } else { 80 };
        let f = font(-(size * pct / 100), 700);
        let oldf = SelectObject(dc, f.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0x00FF_FFFF));
        let mut rc = RECT { left: 0, top: 0, right: size, bottom: size };
        let mut w: Vec<u16> = text.encode_utf16().collect();
        DrawTextW(dc, &mut w, &mut rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        let _ = GdiFlush();

        let px = std::slice::from_raw_parts_mut(bits as *mut u32, (size * size) as usize);
        let (br, bgr, bb) = (((bg >> 16) & 255) as f32, ((bg >> 8) & 255) as f32, (bg & 255) as f32);
        let s = size as f32;
        let r = s * 0.22;
        for y in 0..size {
            for x in 0..size {
                let i = (y * size + x) as usize;
                let cov = (px[i] & 0xFF) as f32 / 255.0;
                // Signed distance to a rounded square, for smooth corners.
                let qx = (x as f32 + 0.5 - s / 2.0).abs() - (s / 2.0 - r);
                let qy = (y as f32 + 0.5 - s / 2.0).abs() - (s / 2.0 - r);
                let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
                let a = (0.5 - d).clamp(0.0, 1.0);
                let mix = |c: f32| (c + (255.0 - c) * cov) as u32;
                px[i] = ((a * 255.0) as u32) << 24 | mix(br) << 16 | mix(bgr) << 8 | mix(bb);
            }
        }
        SelectObject(dc, oldf);
        SelectObject(dc, old);

        let mask = CreateBitmap(size, size, 1, 1, None);
        let info = ICONINFO { fIcon: BOOL(1), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: dib };
        let icon = CreateIconIndirect(&info);
        let _ = DeleteObject(f.into());
        let _ = DeleteObject(dib.into());
        let _ = DeleteObject(mask.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        Ok(icon?)
    }
}
