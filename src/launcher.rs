//! Search box (Win+Alt+Space): a small panel at the top middle of the
//! screen with three tabs, switched with Tab (Shift+Tab back) or a click:
//! - Shortcuts: type, and the matching shortcuts show with their icons;
//! - Run (Win+Alt+Enter): programs on the PATH, your scripts and commands
//!   run before, with the arguments typed after the name;
//! - Desktops (Win+Alt+↓): every desktop with its number of windows; → or
//!   a click on ▸ lists its windows; Enter goes to the desktop, or to the
//!   window wherever it is.
//!
//! ↑ ↓ choose, Enter or a click opens, Esc or a click elsewhere closes.
//! Run tab: → puts the chosen name in the field, Shift+Enter keeps the
//! console window open, Ctrl+Enter runs as administrator.
//! Made fresh each time, like the label, so it opens on the desktop shown now.

use crate::icon;
use mdcore::desks::{self, Desk, Win};
use mdcore::run::{self, Hit, Kind, Past};
use mdcore::search::{rank, Item};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, EM_GETSEL, EM_SETSEL, MEASUREITEMSTRUCT, ODS_SELECTED};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_TAB,
    VK_UP,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass, SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON};
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("MultiDesktopLauncher");
const ROWS: usize = 8;
const TABS: usize = 3;
const ID_EDIT: usize = 1;
const ID_LIST: usize = 2;
/// From the list: a row was clicked (wparam = row, lparam = x in the list).
const WM_ROW_CLICK: u32 = WM_APP + 1;
// Colors, 0xRRGGBB.
const BG: u32 = 0x1F1F1F;
const FIELD: u32 = 0x2B2B2B;
const TEXT: u32 = 0xFFFFFF;
const DIM: u32 = 0x9A9A9A;

/// Which tab.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Shortcuts = 0,
    Run = 1,
    Desktops = 2,
}

impl Tab {
    fn from(i: usize) -> Tab {
        match i % TABS {
            0 => Tab::Shortcuts,
            1 => Tab::Run,
            _ => Tab::Desktops,
        }
    }
}

/// Texts the panel shows (already translated), one per tab where there
/// are several.
pub struct Texts {
    pub tabs: [String; TABS],
    pub placeholder: [String; TABS],
    /// `{n}` is replaced by how many items the tab has.
    pub hint: [String; TABS],
    pub none: [String; TABS],
    /// Right side of a Run row: run before, script, run as typed.
    pub history: String,
    pub script: String,
    pub typed: String,
    /// Desktops tab: "{n} window", "{n} windows", "current", the pinned windows' group.
    pub window: String,
    pub windows: String,
    pub current: String,
    pub everywhere: String,
}

/// What the box does with a row, after it closed, and how it reads the
/// lists of the Run and Desktops tabs (the first time they show).
pub struct Actions {
    /// A shortcut; `admin`: Ctrl+Enter.
    pub open: fn(&Path, bool),
    /// A Run row; (keep the console open, as administrator).
    pub run: fn(&Hit, bool, bool),
    pub load_run: fn() -> (Vec<run::Entry>, Vec<Past>),
    /// Go to a desktop (`None`: stay) and bring a window up (if any).
    pub go: fn(Option<usize>, Option<isize>),
    pub load_desks: fn() -> (Vec<Desk>, Vec<Win>),
}

#[derive(Clone)]
enum Act {
    Open(PathBuf),
    Run(Hit),
    /// A desktop (`None`: the pinned windows' group), opened or not.
    Desk(Option<usize>, bool),
    /// A window: its desktop, its handle.
    Win(Option<usize>, isize),
}

struct Row {
    label: String,
    detail: String,
    icon: Option<PathBuf>,
    act: Act,
    /// A window under its desktop: moved right.
    indent: bool,
    /// The desktop shown now: its name in the accent color.
    mark: bool,
    /// Desktops tab: "▸" or "▾" in its own column, or nothing.
    arrow: &'static str,
}

struct State {
    hwnd: HWND,
    edit: HWND,
    list: HWND,
    tab: Tab,
    items: Vec<Item>,
    recent: Vec<PathBuf>,
    run: Option<(Vec<run::Entry>, Vec<Past>)>,
    desks: Option<(Vec<Desk>, Vec<Win>)>,
    /// Desktops opened with → or ▸.
    open: Vec<Option<usize>>,
    /// The desktop row to select after the next refilter.
    focus: Option<Option<usize>>,
    /// Scroll that row to the top (it was just opened: show its windows).
    to_top: bool,
    rows: Vec<Row>,
    icons: HashMap<PathBuf, HICON>,
    accent: u32,
    texts: Texts,
    big: HFONT,
    small: HFONT,
    field: HFONT,
    brushes: [HBRUSH; 2],
    actions: Actions,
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

// Layout, in pixels at 96 dpi.
fn bar_h() -> i32 {
    scale(4)
}
fn tab_h() -> i32 {
    scale(34)
}
fn tab_w() -> i32 {
    scale(120)
}
fn pad() -> i32 {
    scale(12)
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

fn text_of(h: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(h) } as usize;
    let mut buf = vec![0u16; len + 1];
    unsafe { GetWindowTextW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..len])
}

fn folder_of(p: &Path) -> String {
    p.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn plain(label: String, detail: String, icon: Option<PathBuf>, act: Act) -> Row {
    Row { label, detail, icon, act, indent: false, mark: false, arrow: "" }
}

fn run_row(st: &State, h: Hit) -> Row {
    let detail = match h.kind {
        Kind::History => st.texts.history.clone(),
        Kind::Script => st.texts.script.clone(),
        Kind::Typed => st.texts.typed.clone(),
        Kind::Folder => String::new(),
        Kind::Program => h.path.as_deref().map(folder_of).unwrap_or_default(),
    };
    plain(h.text.clone(), detail, h.path.clone(), Act::Run(h))
}

fn desk_rows(st: &State, q: &str) -> Vec<Row> {
    let Some((list, wins)) = &st.desks else { return Vec::new() };
    desks::rows(list, wins, &st.open, q)
        .into_iter()
        .map(|r| match r {
            desks::Row::Desk { index, count, open } => {
                let name = index.map(|i| list[i].name.clone()).unwrap_or_else(|| st.texts.everywhere.clone());
                let current = index.map(|i| list[i].current).unwrap_or(false);
                let arrow = if open { "▾" } else if count > 0 { "▸" } else { "" };
                let one = if count == 1 { &st.texts.window } else { &st.texts.windows };
                let mut detail = one.replace("{n}", &count.to_string());
                if current {
                    detail = format!("{}  ·  {detail}", st.texts.current);
                }
                Row { label: name, detail, icon: None, act: Act::Desk(index, open), indent: false, mark: current, arrow }
            }
            desks::Row::Win(i) => {
                let w = &wins[i];
                let icon = (!w.exe.as_os_str().is_empty()).then(|| w.exe.clone());
                Row { label: w.title.clone(), detail: w.program(), icon, act: Act::Win(w.desktop, w.hwnd), indent: true, mark: false, arrow: "" }
            }
        })
        .collect()
}

/// How many items the tab has (for the hint line).
fn count(st: &State) -> usize {
    match st.tab {
        Tab::Shortcuts => st.items.len(),
        Tab::Run => st.run.as_ref().map(|r| r.0.len()).unwrap_or(0),
        Tab::Desktops => st.desks.as_ref().map(|d| d.1.len()).unwrap_or(0),
    }
}

/// Fills the list for the tab and the text typed now.
fn refilter(st: &mut State) {
    let q = text_of(st.edit);
    st.rows = match st.tab {
        Tab::Shortcuts => rank(&st.items, &q, &st.recent, ROWS)
            .into_iter()
            .map(|it| plain(it.label.clone(), folder_of(&it.path), Some(it.path.clone()), Act::Open(it.path.clone())))
            .collect(),
        Tab::Run => {
            if st.run.is_none() {
                st.run = Some((st.actions.load_run)());
            }
            let (entries, history) = st.run.as_ref().expect("loaded above");
            let hits = run::rank(entries, history, &q, ROWS);
            hits.into_iter().map(|h| run_row(st, h)).collect()
        }
        Tab::Desktops => {
            if st.desks.is_none() {
                let d = (st.actions.load_desks)();
                // Start on the desktop shown now.
                st.focus = Some(d.0.iter().position(|d| d.current));
                st.desks = Some(d);
            }
            desk_rows(st, &q)
        }
    };
    let sel = match st.focus.take() {
        Some(d) => st.rows.iter().position(|r| matches!(r.act, Act::Desk(i, _) if i == d)).unwrap_or(0),
        None => 0,
    };
    unsafe {
        SendMessageW(st.list, LB_RESETCONTENT, None, None);
        for _ in &st.rows {
            SendMessageW(st.list, LB_ADDSTRING, None, Some(LPARAM(0)));
        }
        if !st.rows.is_empty() {
            SendMessageW(st.list, LB_SETCURSEL, Some(WPARAM(sel)), None);
            if std::mem::take(&mut st.to_top) {
                SendMessageW(st.list, LB_SETTOPINDEX, Some(WPARAM(sel)), None);
            }
        }
        // The list asked for its rows while the state was borrowed (they
        // stayed blank): paint again once this returns.
        let _ = InvalidateRect(Some(st.list), None, true);
        let _ = InvalidateRect(Some(st.hwnd), None, true);
        let _ = InvalidateRect(Some(st.edit), None, true);
    }
}

fn cur(st: &State) -> Option<usize> {
    let i = unsafe { SendMessageW(st.list, LB_GETCURSEL, None, None) }.0;
    (i >= 0 && (i as usize) < st.rows.len()).then_some(i as usize)
}

fn move_selection(st: &State, by: isize) {
    let n = st.rows.len() as isize;
    if n == 0 {
        return;
    }
    let c = cur(st).unwrap_or(0) as isize;
    let next = (c + by).clamp(0, n - 1);
    unsafe {
        SendMessageW(st.list, LB_SETCURSEL, Some(WPARAM(next as usize)), None);
        let _ = InvalidateRect(Some(st.list), None, true);
    }
}

fn set_tab(tab: Tab) {
    if with(|st| st.tab = tab).is_some() {
        with(refilter);
    }
}

fn step_tab(by: usize) {
    if let Some(t) = with(|st| st.tab) {
        set_tab(Tab::from(t as usize + by));
    }
}

/// Desktops tab: opens or closes the desktop of row `i` (a window row:
/// its desktop). `want`: `Some(true)` open, `Some(false)` close, `None` toggle.
fn fold_desk(i: usize, want: Option<bool>) -> bool {
    let changed = with(|st| {
        let (d, is_open) = match st.rows.get(i).map(|r| r.act.clone()) {
            Some(Act::Desk(d, o)) => (d, o),
            Some(Act::Win(d, _)) => (d, true),
            _ => return false,
        };
        let open = want.unwrap_or(!is_open);
        if open == is_open {
            return false;
        }
        st.open.retain(|x| *x != d);
        if open {
            st.open.push(d);
        }
        st.focus = Some(d);
        st.to_top = open;
        true
    })
    .unwrap_or(false);
    if changed {
        with(refilter);
    }
    changed
}

/// Opens, runs or goes to row `i` and closes the panel.
fn act_on(i: usize, keep_open: bool, admin: bool) {
    let chosen = with(|st| (st.rows.get(i).map(|r| r.act.clone()), st.actions.open, st.actions.run, st.actions.go, st.hwnd));
    let Some((Some(act), open, run, go, hwnd)) = chosen else { return };
    if let Act::Desk(None, _) = act {
        // The pinned group is not a place: open it instead.
        fold_desk(i, None);
        return;
    }
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    match act {
        Act::Open(p) => open(&p, admin),
        Act::Run(h) => run(&h, keep_open, admin),
        Act::Desk(d, _) => go(d, None),
        Act::Win(d, h) => go(d, Some(h)),
    }
}

fn open_selected(keep_open: bool, admin: bool) {
    if let Some(Some(i)) = with(|st| cur(st)) {
        act_on(i, keep_open, admin);
    }
}

/// Run tab, →: the chosen row's name goes in the field, to add arguments.
fn complete() -> bool {
    let got = with(|st| {
        let i = cur(st)?;
        let Act::Run(h) = &st.rows[i].act else { return None };
        let text = if h.args.is_empty() && h.kind != Kind::Typed { format!("{} ", h.text) } else { h.text.clone() };
        Some((st.edit, text))
    });
    let Some(Some((edit, text))) = got else { return false };
    let w = mdcore::winutil::wide(&text);
    unsafe {
        let _ = SetWindowTextW(edit, PCWSTR(w.as_ptr()));
        let end = text.encode_utf16().count();
        SendMessageW(edit, EM_SETSEL, Some(WPARAM(end)), Some(LPARAM(end as isize)));
    }
    true
}

fn close() {
    if let Some(h) = with(|st| st.hwnd) {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

fn down(vk: u16) -> bool {
    unsafe { GetKeyState(vk as i32) < 0 }
}

/// Where the caret is: (at the start, at the end) of the text.
fn caret(h: HWND) -> (bool, bool) {
    let (mut start, mut end) = (0u32, 0u32);
    unsafe {
        SendMessageW(h, EM_GETSEL, Some(WPARAM(&mut start as *mut u32 as usize)), Some(LPARAM(&mut end as *mut u32 as isize)));
        (end == 0, end as i32 >= GetWindowTextLengthW(h))
    }
}

/// The typing field: ↑ ↓ PgUp PgDn move in the list, Enter opens, Esc
/// closes, Tab changes the tab, → completes (Run) or opens a desktop,
/// ← closes it (Desktops).
unsafe extern "system" fn edit_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    match msg {
        WM_KEYDOWN => {
            let key = wp.0 as u16;
            let tab = with(|st| st.tab).unwrap_or(Tab::Shortcuts);
            let by = match key {
                k if k == VK_DOWN.0 => 1,
                k if k == VK_UP.0 => -1,
                k if k == VK_NEXT.0 => ROWS as isize,
                k if k == VK_PRIOR.0 => -(ROWS as isize),
                k if k == VK_RETURN.0 => {
                    open_selected(down(VK_SHIFT.0), down(VK_CONTROL.0));
                    return LRESULT(0);
                }
                k if k == VK_ESCAPE.0 => {
                    close();
                    return LRESULT(0);
                }
                k if k == VK_TAB.0 => {
                    step_tab(if down(VK_SHIFT.0) { TABS - 1 } else { 1 });
                    return LRESULT(0);
                }
                k if k == VK_RIGHT.0 && caret(h).1 => {
                    let i = with(|st| cur(st)).flatten();
                    let done = match (tab, i) {
                        (Tab::Run, _) => complete(),
                        (Tab::Desktops, Some(i)) => fold_desk(i, Some(true)),
                        _ => false,
                    };
                    if done {
                        return LRESULT(0);
                    }
                    0
                }
                k if k == VK_LEFT.0 && tab == Tab::Desktops && caret(h).0 => {
                    if let Some(Some(i)) = with(|st| cur(st)) {
                        if fold_desk(i, Some(false)) {
                            return LRESULT(0);
                        }
                    }
                    0
                }
                _ => 0,
            };
            if by != 0 {
                with(|st| move_selection(st, by));
                return LRESULT(0);
            }
        }
        // No beep for Enter, Esc and Tab.
        WM_CHAR if wp.0 == 13 || wp.0 == 27 || wp.0 == 9 || wp.0 == 10 => return LRESULT(0),
        // Grey "Type a shortcut name…" while the field is empty (Windows'
        // own cue banner needs common controls 6, which this app does not load).
        WM_PAINT if GetWindowTextLengthW(h) == 0 => {
            let r = DefSubclassProc(h, msg, wp, lp);
            if let Some((text, font)) = with(|st| (st.texts.placeholder[st.tab as usize].clone(), st.field)) {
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

/// The list: a click tells the panel which row and where (after the list
/// selected it), so a click on the row already selected works too.
unsafe extern "system" fn list_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    let r = DefSubclassProc(h, msg, wp, lp);
    if msg == WM_LBUTTONUP {
        let hit = SendMessageW(h, LB_ITEMFROMPOINT, None, Some(lp)).0 as u32;
        // High word set: below the last row.
        if hit >> 16 == 0 {
            let x = (lp.0 & 0xFFFF) as i16 as isize;
            if let Ok(parent) = GetParent(h) {
                let _ = PostMessageW(Some(parent), WM_ROW_CLICK, WPARAM((hit & 0xFFFF) as usize), LPARAM(x));
            }
        }
    }
    r
}

fn draw_text(dc: HDC, text: &str, rc: RECT, color: u32, flags: DRAW_TEXT_FORMAT) {
    // DrawTextW crashes on an empty string with DT_END_ELLIPSIS.
    if text.is_empty() {
        return;
    }
    let mut t: Vec<u16> = text.encode_utf16().collect();
    let mut rc = rc;
    unsafe {
        SetTextColor(dc, rgb(color));
        DrawTextW(dc, &mut t, &mut rc, flags | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let (id, code) = (wp.0 & 0xFFFF, (wp.0 >> 16) as u32);
            if id == ID_EDIT && code == EN_CHANGE {
                with(refilter);
            }
            LRESULT(0)
        }
        WM_ROW_CLICK => {
            let (i, x) = (wp.0, lp.0 as i32);
            let on_arrow = x < scale(40) && with(|st| matches!(st.rows.get(i).map(|r| &r.act), Some(Act::Desk(..)))).unwrap_or(false);
            if on_arrow {
                fold_desk(i, None);
                if let Some(e) = with(|st| st.edit) {
                    let _ = SetFocus(Some(e));
                }
            } else {
                act_on(i, false, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            // A click on a tab.
            let (x, y) = ((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32);
            if y >= bar_h() && y < bar_h() + tab_h() && x >= pad() {
                let i = ((x - pad()) / tab_w()) as usize;
                if i < TABS {
                    set_tab(Tab::from(i));
                }
            }
            if let Some(e) = with(|st| st.edit) {
                let _ = SetFocus(Some(e));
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
                let Some(row) = st.rows.get(di.itemID as usize) else { return };
                let (label, detail, path, indent, mark, arrow) = (row.label.clone(), row.detail.clone(), row.icon.clone(), row.indent, row.mark, row.arrow);
                let sel = di.itemState.0 & ODS_SELECTED.0 != 0;
                let bg = CreateSolidBrush(rgb(if sel { st.accent } else { FIELD }));
                FillRect(di.hDC, &di.rcItem, bg);
                let _ = DeleteObject(bg.into());
                let left = di.rcItem.left + if indent { scale(28) } else { 0 };
                let size = scale(20);
                let y = di.rcItem.top + (di.rcItem.bottom - di.rcItem.top - size) / 2;
                let ic = path.as_ref().map(|p| icon_of(st, p)).unwrap_or_default();
                if !ic.is_invalid() {
                    let _ = DrawIconEx(di.hDC, left + scale(12), y, ic, size, size, 0, None, DI_NORMAL);
                }
                SetBkMode(di.hDC, TRANSPARENT);
                let old = SelectObject(di.hDC, st.big.into());
                if !arrow.is_empty() {
                    let arc = RECT { left: left + scale(8), right: left + scale(36), ..di.rcItem };
                    draw_text(di.hDC, arrow, arc, if sel { TEXT } else { DIM }, DT_CENTER);
                }
                let text_left = left + scale(44);
                let rc = RECT { left: text_left, right: di.rcItem.right - scale(170), ..di.rcItem };
                let color = if mark && !sel { st.accent | 0x404040 } else { TEXT };
                draw_text(di.hDC, &label, rc, color, DT_LEFT);
                // Where it is (or what it is), small and dim on the right.
                SelectObject(di.hDC, st.small.into());
                let rc = RECT { left: di.rcItem.right - scale(165), right: di.rcItem.right - scale(10), ..di.rcItem };
                draw_text(di.hDC, &detail, rc, if sel { TEXT } else { DIM }, DT_RIGHT);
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
                FillRect(dc, &RECT { bottom: rc.top + bar_h(), ..rc }, bar);
                SetBkMode(dc, TRANSPARENT);
                // The tabs: the chosen one white and underlined.
                let old = SelectObject(dc, st.big.into());
                for i in 0..TABS {
                    let left = pad() + i as i32 * tab_w();
                    let trc = RECT { left, right: left + tab_w(), top: bar_h(), bottom: bar_h() + tab_h() };
                    let on = st.tab as usize == i;
                    draw_text(dc, &st.texts.tabs[i], trc, if on { TEXT } else { DIM }, DT_CENTER);
                    if on {
                        FillRect(dc, &RECT { left: left + scale(14), right: left + tab_w() - scale(14), top: trc.bottom - scale(3), bottom: trc.bottom }, bar);
                    }
                }
                let _ = DeleteObject(bar.into());
                SelectObject(dc, st.small.into());
                let trc = RECT { left: rc.right - scale(120), right: rc.right - pad(), top: bar_h(), bottom: bar_h() + tab_h() };
                draw_text(dc, "Tab ⇆", trc, DIM, DT_RIGHT);
                // The hint line at the bottom (or "no match").
                let t = st.tab as usize;
                let text = if st.rows.is_empty() { st.texts.none[t].clone() } else { st.texts.hint[t].replace("{n}", &count(st).to_string()) };
                let hr = RECT { left: rc.left + scale(16), right: rc.right - scale(16), top: rc.bottom - scale(30), bottom: rc.bottom };
                draw_text(dc, &text, hr, DIM, DT_LEFT);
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

/// Shows the panel on `tab`. Already open: on that tab it closes (the
/// shortcut toggles), on another one it changes tab.
/// `items`: shortcuts it can open; `recent`: opened lately, newest first.
pub fn show(tab: Tab, items: Vec<Item>, recent: Vec<PathBuf>, accent: u32, texts: Texts, actions: Actions) {
    if let Some(open_on) = STATE.with(|s| s.borrow().as_ref().map(|st| st.tab)) {
        if open_on == tab {
            close();
        } else {
            set_tab(tab);
        }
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
        let (pad, field_h, row_h, hint_h) = (pad(), scale(44), scale(34), scale(30));
        let top = bar_h() + tab_h();
        let width = scale(700).min(wa.right - wa.left - scale(40));
        let height = top + pad + field_h + pad + row_h * ROWS as i32 + hint_h;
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
            top + pad + scale(10),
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
            WS_CHILD | WS_VISIBLE | WS_VSCROLL | WINDOW_STYLE((LBS_OWNERDRAWFIXED | LBS_NOINTEGRALHEIGHT) as u32),
            pad,
            top + pad + field_h + pad,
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
        let _ = SetWindowSubclass(list, Some(list_proc), 2, 0);

        STATE.with(|s| {
            *s.borrow_mut() = Some(State {
                hwnd,
                edit,
                list,
                tab,
                items,
                recent,
                run: None,
                desks: None,
                open: Vec::new(),
                focus: None,
                to_top: false,
                rows: Vec::new(),
                icons: HashMap::new(),
                accent,
                texts,
                big,
                small,
                field,
                brushes: [CreateSolidBrush(rgb(BG)), CreateSolidBrush(rgb(FIELD))],
                actions,
            })
        });
        with(refilter);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(edit));
    }
}
