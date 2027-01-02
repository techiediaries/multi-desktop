//! Multi-Desktop tray app: global shortcuts, tray icon with the desktop
//! number, a menu, and a short label on every desktop change.
#![windows_subsystem = "windows"]

mod groups_menu;
mod icon;
mod launcher;
mod osd;
mod settings;

use groups_menu::GroupsMenu;
use mdcore::config::Config;
use mdcore::desktop::{self, DesktopApi};
use mdcore::hotkey::{self, Action};
use mdcore::i18n::I18n;
use mdcore::winutil::{self, wide};
use std::cell::RefCell;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, SendInput, UnregisterHotKey, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, MOD_ALT,
    MOD_WIN, VIRTUAL_KEY,
};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_TRAY: u32 = WM_APP + 1;
/// Posted by the groups shortcut, so the menu opens outside the hotkey handler.
const WM_SHOW_GROUPS: u32 = WM_APP + 2;
/// Posted by the search shortcut: the panel opens outside the hotkey handler.
const WM_SHOW_LAUNCHER: u32 = WM_APP + 6;
const TIMER_POLL: usize = 1;
/// Safety net: shortcuts paused by the settings window come back after 60 s.
const TIMER_RESUME: usize = 2;
const POLL_MS: u32 = 250;

const ID_NEXT: usize = 10;
const ID_PREV: usize = 11;
const ID_NEW: usize = 12;
const ID_REMOVE: usize = 13;
const ID_PIN: usize = 14;
const ID_HIDE: usize = 15;
const ID_SETTINGS: usize = 16;
const ID_TIDY: usize = 19;
const ID_TIDY_UNDO: usize = 20;
const ID_ITEMS: usize = 21;
const ID_HELP: usize = 22;
const ID_REFRESH: usize = 23;
const ID_SEARCH: usize = 24;
const ID_RUN: usize = 25;
const ID_DESKS: usize = 26;
/// How many items each recent list shows.
const RECENT: usize = 8;
/// + index in mdcore::icons::MODES
const ID_ICONS: usize = 30;
const ID_QUIT: usize = 18;
const ID_GO: usize = 1000;
const ID_MOVE: usize = 2000;
const ID_GROUP: usize = 5000;

struct App {
    hwnd: HWND,
    cfg: Config,
    tr: I18n,
    api: Option<Box<dyn DesktopApi>>,
    retry_at: Instant,
    /// Hotkey id N+1 → actions[N].
    actions: Vec<Action>,
    /// (index, count, label) last shown, to redraw only on change.
    shown: Option<(usize, usize, String)>,
    icon: HICON,
    tray_added: bool,
    /// The last app window that had focus (the menu takes focus away).
    last_window: HWND,
    /// The groups menu being shown (owns its icons and paths).
    groups: Option<GroupsMenu>,
    /// The user's own "Show desktop icons" setting (restored on quit).
    base_icons: bool,
    /// Icons mode in place now, and the desktop it is for.
    icons_applied: Option<String>,
    current_id: Option<String>,
}

thread_local! {
    static APP: RefCell<Option<App>> = RefCell::new(None);
}

/// Runs `f` on the app unless it is already busy (a modal loop re-entered
/// the window procedure): then the message is simply skipped.
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|c| c.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

fn copy_wide(dst: &mut [u16], s: &str) {
    let w: Vec<u16> = s.encode_utf16().take(dst.len() - 1).collect();
    dst[..w.len()].copy_from_slice(&w);
    dst[w.len()] = 0;
}

fn short(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max).collect::<String>())
    }
}

impl App {
    fn api(&self) -> Option<&dyn DesktopApi> {
        self.api.as_deref()
    }

    fn connect(&mut self) {
        match desktop::open() {
            Ok(a) => self.api = Some(a),
            Err(e) => {
                winutil::log(&format!("connect: {e:#}"));
                self.api = None;
                self.retry_at = Instant::now() + Duration::from_secs(2);
            }
        }
    }

    fn name_of(&self, index: usize, custom: &Option<String>) -> String {
        custom.clone().unwrap_or_else(|| self.tr.t("desktop.default", &[("n", &(index + 1).to_string())]))
    }

    // ---- tray ----

    fn nid(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uCallbackMessage: WM_TRAY,
            ..Default::default()
        }
    }

    fn update_tray(&mut self, text: &str, tip: &str, color: u32) {
        if let Ok(new) = icon::make(text, color, icon::tray_size()) {
            if !self.icon.0.is_null() {
                unsafe {
                    let _ = DestroyIcon(self.icon);
                }
            }
            self.icon = new;
        }
        if !self.cfg.show_tray {
            return self.remove_tray();
        }
        let mut nid = self.nid();
        nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        nid.hIcon = self.icon;
        copy_wide(&mut nid.szTip, tip);
        unsafe {
            if self.tray_added {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
            } else {
                self.tray_added = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
            }
        }
    }

    fn remove_tray(&mut self) {
        if self.tray_added {
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &self.nid());
            }
            self.tray_added = false;
        }
    }

    fn balloon(&self, text: &str) {
        self.notify(text, true)
    }

    /// Tray notification: a warning (also logged) or plain information.
    fn notify(&self, text: &str, warning: bool) {
        if warning {
            winutil::log(text);
        }
        if !self.tray_added {
            return;
        }
        let mut nid = self.nid();
        nid.uFlags = NIF_INFO;
        nid.dwInfoFlags = if warning { NIIF_WARNING } else { NIIF_INFO };
        copy_wide(&mut nid.szInfoTitle, &self.tr.t("app.name", &[]));
        copy_wide(&mut nid.szInfo, text);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    // ---- settings ----

    fn unregister_hotkeys(&mut self) {
        for id in 1..=self.actions.len() {
            unsafe {
                let _ = UnregisterHotKey(Some(self.hwnd), id as i32);
            }
        }
        self.actions.clear();
    }

    fn register_hotkeys(&mut self) {
        self.unregister_hotkeys();
        let mut failed = Vec::new();
        for (action, text) in hotkey::bindings(&self.cfg.hotkeys) {
            let ok = match hotkey::parse(&text) {
                Ok((mods, vk)) => unsafe {
                    RegisterHotKey(Some(self.hwnd), self.actions.len() as i32 + 1, mods, vk).is_ok()
                },
                Err(e) => {
                    winutil::log(&format!("hotkey: {e}"));
                    false
                }
            };
            self.actions.push(if ok { action } else { Action::ToggleTray });
            if !ok {
                failed.push(text);
            }
        }
        if !failed.is_empty() {
            self.balloon(&self.tr.t("msg.hotkeys_failed", &[("list", &failed.join(", "))]));
        }
    }

    fn load_settings(&mut self) {
        let (cfg, err) = Config::load();
        self.cfg = cfg;
        self.tr = I18n::new(&self.cfg.language);
        self.shown = None;
        self.icons_applied = None;
        self.register_hotkeys();
        self.poll();
        if let Some(e) = err {
            self.balloon(&self.tr.t("msg.config_error", &[("error", &e)]));
        }
    }

    // ---- icons per desktop ----

    fn icons_mode(&self) -> String {
        self.current_id
            .as_ref()
            .and_then(|id| self.cfg.desktop_icons.get(id))
            .filter(|m| mdcore::icons::MODES.contains(&m.as_str()))
            .cloned()
            .unwrap_or_else(|| "show".into())
    }

    fn set_icons_mode(&mut self, mode: &str) {
        let Some(id) = self.current_id.clone() else { return };
        if mode == "show" {
            self.cfg.desktop_icons.remove(&id);
        } else {
            self.cfg.desktop_icons.insert(id, mode.to_string());
        }
        self.cfg.save();
        self.poll();
    }

    // ---- watching ----

    /// Every 250 ms: notices desktop changes made in any way (our shortcuts,
    /// Win+Ctrl+arrows, Task View, touchpad) and redraws icon and label.
    fn poll(&mut self) {
        let fg = winutil::foreground();
        if fg != self.hwnd && winutil::is_app_window(fg) {
            self.last_window = fg;
        }
        if self.api.is_none() {
            if Instant::now() < self.retry_at {
                return;
            }
            self.connect();
        }
        let Some(api) = self.api() else { return };
        let state = api.list().and_then(|l| Ok((api.current_index()?, l)));
        let (index, list) = match state {
            Ok(s) => s,
            Err(e) => {
                // Explorer restarted: the shell objects are gone. Reconnect.
                winutil::log(&format!("poll: {e:#}"));
                self.api = None;
                return;
            }
        };
        // Icons for this desktop (every check: a switch can come from anywhere).
        self.current_id = list.get(index).map(|d| mdcore::desktop::guid_string(&d.id));
        let mode = self.icons_mode();
        // With items kept for some desktops, every switch changes what is hidden.
        let key = if self.cfg.desktop_items.is_empty() {
            mode.clone()
        } else {
            format!("{mode}|{}|{}", self.current_id.as_deref().unwrap_or(""), list.len())
        };
        if self.icons_applied.as_deref() != Some(key.as_str()) {
            let existing: Vec<String> = list.iter().map(|d| mdcore::desktop::guid_string(&d.id)).collect();
            let current = self.current_id.clone().unwrap_or_default();
            let away = mdcore::icons::elsewhere(&winutil::desktop_dir(), &self.cfg.desktop_items, &current, &existing);
            mdcore::icons::apply(&mode, self.base_icons, &away);
            self.icons_applied = Some(key);
        }
        let custom = list.get(index).and_then(|d| d.name.clone());
        let name = self.name_of(index, &custom);
        let n = (index + 1).to_string();
        let label = match &custom {
            Some(c) => self.tr.t("desktop.label", &[("n", &n), ("name", c)]),
            None => name.clone(),
        };
        let now = (index, list.len(), label.clone());
        if self.shown.as_ref() == Some(&now) {
            return;
        }
        let changed_desktop = self.shown.as_ref().map(|s| s.0 != index).unwrap_or(false);
        let text = match (self.cfg.tray_style.as_str(), &custom) {
            ("initial", Some(c)) => c.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or(n.clone()),
            _ => n.clone(),
        };
        let tip = self.tr.t("tray.tooltip", &[("n", &n), ("count", &list.len().to_string()), ("name", &name)]);
        let color = self.cfg.color(index);
        self.update_tray(&text, &tip, color);
        if changed_desktop && self.cfg.osd {
            osd::show(&label, color, self.cfg.osd_ms);
        }
        self.shown = Some(now);
    }

    // ---- actions ----

    /// The window a shortcut acts on: the focused one, if it is an app window.
    fn target_window(&self) -> Option<HWND> {
        let fg = winutil::foreground();
        if fg != self.hwnd && winutil::is_app_window(fg) {
            Some(fg)
        } else {
            None
        }
    }

    fn switch(&mut self, index: usize, focus: Option<HWND>) {
        let Some(api) = self.api() else { return };
        winutil::focus_taskbar();
        if let Err(e) = api.switch_to(index) {
            return winutil::log(&format!("switch: {e:#}"));
        }
        match focus {
            Some(h) => unsafe {
                let _ = SetForegroundWindow(h);
            },
            None => winutil::focus_top_window(api),
        }
        self.poll();
    }

    fn neighbor(&self, forward: bool) -> Option<usize> {
        let api = self.api()?;
        let (cur, n) = (api.current_index().ok()?, api.count().ok()?);
        match (forward, self.cfg.wrap) {
            (true, _) if cur + 1 < n => Some(cur + 1),
            (true, true) => Some(0),
            (false, _) if cur > 0 => Some(cur - 1),
            (false, true) => Some(n - 1),
            _ => None,
        }
    }

    fn move_window(&mut self, hwnd: HWND, index: usize, follow: bool) {
        let Some(api) = self.api() else { return };
        if let Err(e) = api.move_window(hwnd, index) {
            return winutil::log(&format!("move: {e:#}"));
        }
        if follow {
            self.switch(index, Some(hwnd));
        }
    }

    fn toggle_pin(&mut self, hwnd: HWND) {
        let Some(api) = self.api() else { return };
        let r = api.is_window_pinned(hwnd).and_then(|p| api.set_window_pinned(hwnd, !p));
        if let Err(e) = r {
            winutil::log(&format!("pin: {e:#}"));
        }
    }

    fn toggle_tray(&mut self) {
        self.cfg.show_tray = !self.cfg.show_tray;
        self.cfg.save();
        self.shown = None;
        if !self.cfg.show_tray {
            self.remove_tray();
        }
        self.poll();
    }

    fn run(&mut self, action: Action) {
        let count = self.api().and_then(|a| a.count().ok()).unwrap_or(0);
        match action {
            Action::GoTo(i) if i < count => self.switch(i, None),
            Action::Next | Action::Prev => {
                if let Some(i) = self.neighbor(action == Action::Next) {
                    self.switch(i, None)
                }
            }
            Action::MoveFollow(i) | Action::MoveTo(i) if i < count => {
                if let Some(h) = self.target_window() {
                    self.move_window(h, i, matches!(action, Action::MoveFollow(_)))
                }
            }
            Action::MoveNext | Action::MovePrev => {
                if let (Some(h), Some(i)) = (self.target_window(), self.neighbor(action == Action::MoveNext)) {
                    self.move_window(h, i, true)
                }
            }
            Action::TogglePin => {
                if let Some(h) = self.target_window() {
                    self.toggle_pin(h)
                }
            }
            Action::NewDesktop => {
                if let Some(i) = self.api().and_then(|a| a.create().ok()) {
                    self.switch(i, None)
                }
            }
            Action::ToggleTray => self.toggle_tray(),
            Action::ToggleIcons => {
                let next = if self.icons_mode() == "show" { "hide_all" } else { "show" };
                self.set_icons_mode(next)
            }
            Action::Launcher => unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_SHOW_LAUNCHER, WPARAM(0), LPARAM(0));
            },
            Action::Run => unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_SHOW_LAUNCHER, WPARAM(1), LPARAM(0));
            },
            Action::Desktops => unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_SHOW_LAUNCHER, WPARAM(2), LPARAM(0));
            },
            Action::GroupsMenu => unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_SHOW_GROUPS, WPARAM(0), LPARAM(0));
            },
            _ => {}
        }
    }

    /// Refresh: read the settings again, apply the icons of this desktop,
    /// redraw the desktop, then open the menu again with fresh lists.
    fn refresh(&mut self) {
        self.load_settings();
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
            let _ = PostMessageW(Some(self.hwnd), WM_TRAY, WPARAM(0), LPARAM(WM_RBUTTONUP as isize));
        }
    }

    /// The search box on `tab`, in this desktop's color.
    fn show_launcher(&mut self, tab: launcher::Tab) {
        let accent = self.cfg.color(self.shown.as_ref().map(|s| s.0).unwrap_or(0));
        open_search(tab, &self.cfg, &self.tr, accent);
    }

    // ---- menu ----

    /// Only the shortcut groups, for the groups shortcut.
    fn build_groups_menu(&mut self) -> Option<HMENU> {
        let root = winutil::groups_root(&self.cfg.groups_folder);
        let (menu, g) = GroupsMenu::build(&root, ID_GROUP, &self.tr)?;
        self.groups = Some(g);
        Some(menu)
    }

    /// Recent shortcuts: the newest on the desktop and in the groups, and the
    /// last ones opened from these menus. Uses the groups menu's ids, so
    /// build_groups_menu comes first.
    fn build_recent_menu(&mut self) -> Option<HMENU> {
        let root = winutil::groups_root(&self.cfg.groups_folder);
        let added = mdcore::recent::added(&winutil::desktop_dir(), &root, RECENT);
        let opened = mdcore::recent::opened(&winutil::data_dir(), RECENT);
        let (h_added, h_opened, none) =
            (self.tr.t("menu.recent_added", &[]), self.tr.t("menu.recent_opened", &[]), self.tr.t("menu.recent_none", &[]));
        let gm = self.groups.as_mut()?;
        unsafe {
            let menu = CreatePopupMenu().ok()?;
            gm.add_list(menu, &h_added, &added, &none);
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            gm.add_list(menu, &h_opened, &opened, &none);
            Some(menu)
        }
    }

    /// "\tWin+Alt+S": a menu item's shortcut, shown on the right. Empty if off.
    fn key(&self, shortcut: &str, n: Option<usize>) -> String {
        let p = hotkey::pretty(shortcut, n);
        if p.is_empty() { p } else { format!("\t{p}") }
    }

    fn build_menu(&mut self) -> Option<HMENU> {
        let groups = self.build_groups_menu();
        let recent = self.build_recent_menu();
        let api = self.api()?;
        let list = api.list().ok()?;
        let cur = api.current_index().ok()?;
        let add = |m: HMENU, flags: MENU_ITEM_FLAGS, id: usize, text: &str| unsafe {
            let t = wide(text);
            let _ = AppendMenuW(m, flags, id, PCWSTR(t.as_ptr()));
        };
        let label = |i: usize| format!("&{}  {}", i + 1, self.name_of(i, &list[i].name));
        unsafe {
            let m = CreatePopupMenu().ok()?;
            let title = format!("{} {} — {}", self.tr.t("app.name", &[]), env!("CARGO_PKG_VERSION"), self.name_of(cur, &list[cur].name));
            let hk = self.cfg.hotkeys.clone();
            add(m, MF_STRING | MF_GRAYED, 0, &title);
            add(m, MF_SEPARATOR, 0, "");
            if let Some(g) = groups {
                add(m, MF_POPUP, g.0 as usize, &(self.tr.t("menu.groups", &[]) + &self.key(&hk.groups, None)));
            }
            if let Some(r) = recent {
                add(m, MF_POPUP, r.0 as usize, &self.tr.t("menu.recent", &[]));
            }
            // Keyboard shortcuts guide: every shortcut that is on, then the full guide.
            let keys = CreatePopupMenu().ok()?;
            let all = [
                ("go_to", &hk.go_to), ("move_follow", &hk.move_follow), ("move_to", &hk.move_to), ("next", &hk.next),
                ("prev", &hk.prev), ("move_next", &hk.move_next), ("move_prev", &hk.move_prev), ("pin", &hk.pin),
                ("new_desktop", &hk.new_desktop), ("groups", &hk.groups), ("toggle_icons", &hk.toggle_icons), ("launcher", &hk.launcher), ("run", &hk.run), ("desktops", &hk.desktops),
                ("toggle_tray", &hk.toggle_tray),
            ];
            for (name, sc) in all {
                if !sc.is_empty() {
                    add(keys, MF_STRING, 0, &(self.tr.t(&format!("action.{name}"), &[]) + &self.key(sc, None)));
                }
            }
            add(keys, MF_SEPARATOR, 0, "");
            add(keys, MF_STRING, ID_HELP, &self.tr.t("menu.keys_guide", &[]));
            add(m, MF_POPUP, keys.0 as usize, &self.tr.t("menu.keys", &[]));
            add(m, MF_STRING, ID_SEARCH, &(self.tr.t("menu.search", &[]) + &self.key(&hk.launcher, None)));
            add(m, MF_STRING, ID_RUN, &(self.tr.t("menu.run", &[]) + &self.key(&hk.run, None)));
            add(m, MF_STRING, ID_DESKS, &(self.tr.t("menu.desks", &[]) + &self.key(&hk.desktops, None)));
            add(m, MF_STRING, ID_REFRESH, &self.tr.t("menu.refresh", &[]));
            let mode = self.tr.t(&format!("tidy.mode.{}", self.cfg.tidy.mode), &[]);
            add(m, MF_STRING, ID_TIDY, &self.tr.t("menu.tidy", &[("mode", &mode)]));
            let can_undo = mdcore::tidy::last(&winutil::data_dir()).is_some();
            add(m, if can_undo { MF_STRING } else { MF_STRING | MF_GRAYED }, ID_TIDY_UNDO, &self.tr.t("menu.tidy_undo", &[]));
            let icons = CreatePopupMenu().ok()?;
            let cur_mode = self.icons_mode();
            for (i, mode) in mdcore::icons::MODES.iter().enumerate() {
                let flags = if cur_mode == *mode { MF_STRING | MF_CHECKED } else { MF_STRING };
                // Win+Alt+H switches between Show and Hide all.
                let k = if *mode == "show" || *mode == "hide_all" { self.key(&hk.toggle_icons, None) } else { String::new() };
                add(icons, flags, ID_ICONS + i, &(self.tr.t(&format!("icons.{mode}"), &[]) + &k));
            }
            add(m, MF_POPUP, icons.0 as usize, &self.tr.t("menu.icons", &[]));
            add(m, MF_STRING, ID_ITEMS, &self.tr.t("menu.items", &[]));
            add(m, MF_SEPARATOR, 0, "");

            let go = CreatePopupMenu().ok()?;
            for i in 0..list.len() {
                let k = if i < 9 { self.key(&hk.go_to, Some(i + 1)) } else { String::new() };
                add(go, if i == cur { MF_STRING | MF_CHECKED } else { MF_STRING }, ID_GO + i, &(label(i) + &k));
            }
            add(m, MF_POPUP, go.0 as usize, &self.tr.t("menu.go_to", &[]));
            add(m, MF_STRING, ID_NEXT, &(self.tr.t("menu.next", &[]) + &self.key(&hk.next, None)));
            add(m, MF_STRING, ID_PREV, &(self.tr.t("menu.prev", &[]) + &self.key(&hk.prev, None)));
            add(m, MF_STRING, ID_NEW, &(self.tr.t("menu.new", &[]) + &self.key(&hk.new_desktop, None)));
            add(m, if list.len() < 2 { MF_STRING | MF_GRAYED } else { MF_STRING }, ID_REMOVE, &self.tr.t("menu.remove", &[]));
            add(m, MF_SEPARATOR, 0, "");

            let w = self.last_window;
            if !w.0.is_null() && IsWindow(Some(w)).as_bool() {
                let title = short(&winutil::window_title(w), 32);
                let on = api.window_desktop(w).ok().flatten();
                let mv = CreatePopupMenu().ok()?;
                for i in 0..list.len() {
                    let k = if i < 9 { self.key(&hk.move_to, Some(i + 1)) } else { String::new() };
                    add(mv, if Some(i) == on { MF_STRING | MF_GRAYED } else { MF_STRING }, ID_MOVE + i, &(label(i) + &k));
                }
                add(m, MF_POPUP, mv.0 as usize, &self.tr.t("menu.move_window", &[("title", &title)]));
                let pinned = api.is_window_pinned(w).unwrap_or(false);
                add(m, if pinned { MF_STRING | MF_CHECKED } else { MF_STRING }, ID_PIN, &(self.tr.t("menu.pin", &[("title", &title)]) + &self.key(&hk.pin, None)));
            } else {
                add(m, MF_STRING | MF_GRAYED, 0, &self.tr.t("menu.no_window", &[]));
            }
            add(m, MF_SEPARATOR, 0, "");
            add(m, MF_STRING, ID_HIDE, &self.tr.t("menu.hide_tray", &[("key", &hotkey::pretty(&hk.toggle_tray, None))]));
            add(m, MF_STRING, ID_SETTINGS, &self.tr.t("menu.settings", &[]));
            add(m, MF_STRING, ID_HELP, &self.tr.t("menu.help", &[]));
            add(m, MF_SEPARATOR, 0, "");
            add(m, MF_STRING, ID_QUIT, &self.tr.t("menu.quit", &[]));
            Some(m)
        }
    }

    /// "Tidy the desktop" with the saved settings, then a short report.
    fn tidy(&mut self) {
        let r = mdcore::tidy::plan_for(&self.cfg, &self.tr)
            .and_then(|(root, moves)| mdcore::tidy::apply(&root, &moves, &winutil::data_dir()));
        match r {
            Ok(s) if s.moved == 0 && s.errors.is_empty() => self.notify(&self.tr.t("tidy.nothing", &[]), false),
            Ok(s) => {
                let mut text = self.tr.t("tidy.done", &[("n", &s.moved.to_string()), ("folders", &s.buckets.len().to_string())]);
                if !s.errors.is_empty() {
                    for e in &s.errors {
                        winutil::log(&format!("tidy: {e}"));
                    }
                    text = format!("{text} {}", self.tr.t("tidy.errors", &[("n", &s.errors.len().to_string())]));
                }
                self.notify(&text, !s.errors.is_empty());
            }
            Err(e) => self.balloon(&format!("{e:#}")),
        }
    }

    fn tidy_undo(&mut self) {
        match mdcore::tidy::undo_last(&winutil::data_dir()) {
            Ok((n, left)) => {
                let mut text = self.tr.t("tidy.undone", &[("n", &n.to_string())]);
                for e in &left {
                    winutil::log(&format!("undo: {e}"));
                }
                if !left.is_empty() {
                    text = format!("{text} {}", self.tr.t("tidy.errors", &[("n", &left.len().to_string())]));
                }
                self.notify(&text, !left.is_empty());
            }
            Err(e) => self.balloon(&format!("{e:#}")),
        }
    }

    fn command(&mut self, id: usize) {
        let w = self.last_window;
        match id {
            ID_NEXT => self.run(Action::Next),
            ID_PREV => self.run(Action::Prev),
            ID_NEW => self.run(Action::NewDesktop),
            ID_REMOVE => {
                if let Some(api) = self.api() {
                    if let Some(i) = api.current_index().ok() {
                        let _ = api.remove(i);
                    }
                }
                self.poll();
            }
            ID_PIN => self.toggle_pin(w),
            ID_HIDE => self.toggle_tray(),
            ID_TIDY => self.tidy(),
            ID_TIDY_UNDO => self.tidy_undo(),
            i if (ID_ICONS..ID_ICONS + mdcore::icons::MODES.len()).contains(&i) => self.set_icons_mode(mdcore::icons::MODES[i - ID_ICONS]),
            ID_SETTINGS => open_settings(None),
            ID_ITEMS => open_settings(Some("items")),
            ID_HELP => open_settings(Some("help")),
            ID_REFRESH => self.refresh(),
            ID_SEARCH => self.show_launcher(launcher::Tab::Shortcuts),
            ID_RUN => self.show_launcher(launcher::Tab::Run),
            ID_DESKS => self.show_launcher(launcher::Tab::Desktops),
            ID_QUIT => unsafe {
                let _ = DestroyWindow(self.hwnd);
            },
            i if (ID_GO..ID_MOVE).contains(&i) => self.switch(i - ID_GO, None),
            i if (ID_MOVE..ID_GROUP).contains(&i) => self.move_window(w, i - ID_MOVE, false),
            i if i >= ID_GROUP => {
                if let Some(p) = self.groups.as_ref().and_then(|g| g.path_for(i)).cloned() {
                    open_path(&p);
                    if p.is_file() {
                        mdcore::recent::record(&winutil::data_dir(), &p);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Taps vk 0xE8 (not given to any key): see WM_HOTKEY.
fn mask_key() {
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0xE8), dwFlags: flags, ..Default::default() } },
    };
    let inputs = [key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

/// The settings window is this program with `--settings`, in its own process.
fn open_settings(section: Option<&str>) {
    if let Ok(exe) = std::env::current_exe() {
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("--settings");
        if let Some(s) = section {
            cmd.args(["--section", s]);
        }
        if let Err(e) = cmd.spawn() {
            winutil::log(&format!("settings: {e}"));
        }
    }
}

/// Opens a shortcut, file or folder as Explorer would.
fn open_path(p: &std::path::Path) {
    let file = wide(&p.to_string_lossy());
    let dir = wide(&p.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default());
    unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(file.as_ptr()), PCWSTR::null(), PCWSTR(dir.as_ptr()), SW_SHOWNORMAL);
    }
}

fn show_menu(hwnd: HWND, groups_only: bool) {
    let built = with_app(|a| if groups_only { a.build_groups_menu() } else { a.build_menu() });
    let Some(Some(menu)) = built else { return };
    let cmd = unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd); // so the menu closes on an outside click
        let c = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, pt.x, pt.y, None, hwnd, None);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        c.0 as usize
    };
    if cmd != 0 {
        with_app(|a| a.command(cmd));
    }
    with_app(|a| a.groups = None); // frees the menu icons
}

static mut TASKBAR_CREATED: u32 = 0;

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            // Alt (or Win) is still held. The system never saw the other key
            // (we took it), so on release the program in front would think
            // Alt was pressed alone: its menu bar would open, and Alt+Shift
            // would switch the keyboard layout. A tap of an unused key tells
            // the system "another key was pressed" (AutoHotkey does the same).
            let mods = (lp.0 as u32) & 0xFFFF;
            if mods & (MOD_ALT.0 | MOD_WIN.0) != 0 {
                mask_key();
            }
            with_app(|a| {
                if let Some(&act) = a.actions.get((wp.0 as usize).wrapping_sub(1)) {
                    a.run(act)
                }
            });
        }
        WM_TIMER if wp.0 == TIMER_POLL => {
            with_app(|a| a.poll());
        }
        WM_TRAY => match (lp.0 as u32) & 0xFFFF {
            WM_LBUTTONUP => {
                with_app(|a| a.run(Action::Next));
            }
            WM_RBUTTONUP => show_menu(hwnd, false),
            _ => {}
        },
        WM_SHOW_GROUPS => show_menu(hwnd, true),
        WM_SHOW_LAUNCHER => {
            let tab = match wp.0 {
                1 => launcher::Tab::Run,
                2 => launcher::Tab::Desktops,
                _ => launcher::Tab::Shortcuts,
            };
            with_app(|a| a.show_launcher(tab));
        }
        winutil::WM_MD_RELOAD => {
            with_app(|a| a.load_settings());
        }
        winutil::WM_MD_PAUSE => {
            with_app(|a| a.unregister_hotkeys());
            SetTimer(Some(hwnd), TIMER_RESUME, 60_000, None);
        }
        winutil::WM_MD_RESUME => {
            let _ = KillTimer(Some(hwnd), TIMER_RESUME);
            with_app(|a| a.register_hotkeys());
        }
        WM_TIMER if wp.0 == TIMER_RESUME => {
            let _ = KillTimer(Some(hwnd), TIMER_RESUME);
            with_app(|a| a.register_hotkeys());
        }
        WM_ENDSESSION if wp.0 != 0 => {
            // Windows is shutting down or logging off: the program is ended
            // without WM_DESTROY, so give the hidden items back now.
            let _ = KillTimer(Some(hwnd), TIMER_POLL);
            with_app(|a| mdcore::icons::apply("show", a.base_icons, &[]));
        }
        WM_DESTROY => {
            // Leave the desktop as the user had it.
            with_app(|a| mdcore::icons::apply("show", a.base_icons, &[]));
            with_app(|a| a.remove_tray());
            PostQuitMessage(0);
        }
        m if m == TASKBAR_CREATED && m != 0 => {
            // Explorer restarted: add the icon again and reconnect.
            with_app(|a| {
                a.tray_added = false;
                a.shown = None;
                a.api = None;
                a.retry_at = Instant::now();
                a.poll();
            });
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

/// What the search box shows before anything is typed: opened lately,
/// then added lately.
fn recent_for_search(groups_folder: &str) -> Vec<std::path::PathBuf> {
    let mut v = mdcore::recent::opened(&winutil::data_dir(), 30);
    for p in mdcore::recent::added(&winutil::desktop_dir(), &winutil::groups_root(groups_folder), 10) {
        if !v.contains(&p) {
            v.push(p);
        }
    }
    v
}

/// Opens the search box (both tabs, starting on `tab`).
fn open_search(tab: launcher::Tab, cfg: &Config, tr: &I18n, accent: u32) {
    let items = mdcore::search::collect(&winutil::search_roots(&cfg.groups_folder));
    let recent = recent_for_search(&cfg.groups_folder);
    let t = |k: &str| tr.t(k, &[]);
    let texts = launcher::Texts {
        tabs: [t("launcher.tab"), t("run.tab"), t("desks.tab")],
        placeholder: [t("launcher.placeholder"), t("run.placeholder"), t("desks.placeholder")],
        hint: [t("launcher.hint"), t("run.hint"), t("desks.hint")],
        none: [t("launcher.none"), t("run.none"), t("desks.none")],
        history: t("run.history"),
        script: t("run.script"),
        typed: t("run.typed"),
        window: t("desks.window"),
        windows: t("desks.windows"),
        current: t("desks.current"),
        everywhere: t("desks.everywhere"),
    };
    let actions = launcher::Actions { open: open_shortcut, run: run_hit, load_run, go: go_desk, load_desks };
    launcher::show(tab, items, recent, accent, texts, actions);
}

/// ShellExecute with "open", or "runas" (as administrator). True if it started.
fn shell(admin: bool, file: &str, params: &str, dir: &str) -> bool {
    let (f, p, d) = (wide(file), wide(params), wide(dir));
    let verb = if admin { w!("runas") } else { w!("open") };
    let r = unsafe { ShellExecuteW(None, verb, PCWSTR(f.as_ptr()), PCWSTR(p.as_ptr()), PCWSTR(d.as_ptr()), SW_SHOWNORMAL) };
    r.0 as isize > 32
}

/// Search box, Shortcuts tab: open it and remember it.
fn open_shortcut(p: &std::path::Path, admin: bool) {
    let dir = p.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    if shell(admin, &p.to_string_lossy(), "", &dir) {
        mdcore::recent::record(&winutil::data_dir(), p);
    }
}

/// Search box, Run tab: run it and put it in the history.
fn run_hit(h: &mdcore::run::Hit, keep_open: bool, admin: bool) {
    let (file, params, dir) = mdcore::run::plan(h, keep_open);
    if shell(admin, &file, &params, &dir) {
        mdcore::run::record(&winutil::data_dir(), h);
    }
}

/// What the Run tab suggests: scripts (own folder, then `run_folders`),
/// programs on the PATH, and the history.
fn load_run() -> (Vec<mdcore::run::Entry>, Vec<mdcore::run::Past>) {
    let (cfg, _) = Config::load();
    let tr = I18n::new(&cfg.language);
    let mut dirs = vec![winutil::scripts_dir()];
    dirs.extend(cfg.run_folders.iter().filter(|s| !s.trim().is_empty()).map(std::path::PathBuf::from));
    let path = std::env::var("PATH").unwrap_or_default();
    let ext = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
    let entries = mdcore::run::collect(&dirs, &tr.t("run.folder", &[]), &path, &ext);
    (entries, mdcore::run::history(&winutil::data_dir()))
}

/// Desktops tab: the desktops (named as in the tray menu) and every app
/// window with its desktop (`None` when pinned to all). Its own connection
/// to the desktops, so it works in the tray app and alone.
fn load_desks() -> (Vec<mdcore::desks::Desk>, Vec<mdcore::desks::Win>) {
    let Ok(api) = desktop::open() else { return Default::default() };
    let (cfg, _) = Config::load();
    let tr = I18n::new(&cfg.language);
    let list = api.list().unwrap_or_default();
    let cur = api.current_index().unwrap_or(0);
    let desks = list
        .iter()
        .map(|d| mdcore::desks::Desk {
            name: d.name.clone().unwrap_or_else(|| tr.t("desktop.default", &[("n", &(d.index + 1).to_string())])),
            current: d.index == cur,
        })
        .collect();
    let wins = winutil::app_windows()
        .into_iter()
        .filter(|&h| !winutil::is_ghost(h))
        .filter_map(|h| {
            let desktop = if api.is_window_pinned(h).unwrap_or(false) { None } else { Some(api.window_desktop(h).ok()??) };
            Some(mdcore::desks::Win { hwnd: h.0 as isize, title: winutil::window_title(h), exe: winutil::window_exe(h), desktop })
        })
        .collect();
    (desks, wins)
}

/// Desktops tab: go to desktop `desk` (if another), then bring `win` up
/// (or, with no window, the top window there, like Win+Ctrl+arrow).
fn go_desk(desk: Option<usize>, win: Option<isize>) {
    let Ok(api) = desktop::open() else { return };
    if let Some(d) = desk {
        if api.current_index().ok() != Some(d) {
            winutil::focus_taskbar();
            let _ = api.switch_to(d);
        }
    }
    match win {
        Some(h) => winutil::activate(HWND(h as *mut _)),
        None => winutil::focus_top_window(&*api),
    }
}

/// `multi-desktop.exe --search` (or `--run`, `--desktops`): only the search box, in its
/// own process (to start it from elsewhere), then exit when it closes.
fn search_alone(tab: launcher::Tab) {
    unsafe {
        let _ = SetProcessDPIAware();
    }
    let _ = mdcore::init_com();
    let (cfg, _) = Config::load();
    let tr = I18n::new(&cfg.language);
    open_search(tab, &cfg, &tr, cfg.color(0));
    unsafe {
        let mut msg = MSG::default();
        while launcher::is_open() && GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn main() {
    // No console to print to: a crash goes to log.txt in the data folder.
    std::panic::set_hook(Box::new(|info| winutil::log(&format!("crash: {info}"))));
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--settings") {
        let section = args.iter().position(|a| a == "--section").and_then(|i| args.get(i + 1)).cloned();
        return settings::run(section);
    }
    if args.iter().any(|a| a == "--search") {
        return search_alone(launcher::Tab::Shortcuts);
    }
    if args.iter().any(|a| a == "--run") {
        return search_alone(launcher::Tab::Run);
    }
    if args.iter().any(|a| a == "--desktops") {
        return search_alone(launcher::Tab::Desktops);
    }
    unsafe {
        // One copy at a time.
        let _mutex = CreateMutexW(None, false, w!("Local\\MultiDesktop.Single"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        let _ = SetProcessDPIAware();
    }
    let (cfg, cfg_err) = Config::load();
    let tr = I18n::new(&cfg.language);
    if let Err(e) = mdcore::init_com() {
        winutil::log(&format!("COM: {e:#}"));
        return;
    }
    // Refuse clearly on an unknown Windows build instead of failing later.
    if let Err(e) = desktop::open() {
        let msg = wide(&tr.t("msg.unsupported", &[("error", &format!("{e:#}"))]));
        let title = wide(&tr.t("app.name", &[]));
        unsafe {
            MessageBoxW(None, PCWSTR(msg.as_ptr()), PCWSTR(title.as_ptr()), MB_ICONERROR);
        }
        return;
    }
    unsafe {
        TASKBAR_CREATED = RegisterWindowMessageW(w!("TaskbarCreated"));
        let module = GetModuleHandleW(None).expect("module");
        let class = w!("MultiDesktopMain"); // = winutil::TRAY_CLASS
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: module.into(), lpszClassName: class, ..Default::default() };
        RegisterClassW(&wc);
        // A hidden top-level window (not message-only: those miss TaskbarCreated).
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0), class, w!("Multi-Desktop"), WS_OVERLAPPED, 0, 0, 0, 0, None, None, Some(module.into()), None,
        )
        .expect("window");
        APP.with(|c| {
            *c.borrow_mut() = Some(App {
                hwnd,
                cfg,
                tr,
                api: None,
                retry_at: Instant::now(),
                actions: Vec::new(),
                shown: None,
                icon: HICON::default(),
                tray_added: false,
                last_window: HWND::default(),
                groups: None,
                base_icons: mdcore::icons::base_visible_at_start(),
                icons_applied: None,
                current_id: None,
            })
        });
        with_app(|a| {
            a.connect();
            a.poll();
            a.register_hotkeys();
            if let Some(e) = cfg_err {
                a.balloon(&a.tr.t("msg.config_error", &[("error", &e)]));
            }
        });
        SetTimer(Some(hwnd), TIMER_POLL, POLL_MS, None);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
