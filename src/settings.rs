//! Settings window (PLAN.md P4): `multi-desktop.exe --settings`.
//!
//! An HTML page (settings_ui.html) in a WebView2 window. The page asks for
//! things with `window.ipc.postMessage({id, cmd, args})`; `handle` answers
//! through `window.__reply({id, ok, data | error})`. The page edits a copy
//! of config.json; Save writes it and tells the tray app to reload.

use anyhow::{anyhow, bail, Result};
use mdcore::config::{self, Config};
use mdcore::desktop::{self, DesktopApi};
use mdcore::i18n::{self, I18n};
use mdcore::{hotkey, winutil};
use serde_json::{json, Value};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SetForegroundWindow, SW_SHOWNORMAL};

const UI: &str = include_str!("settings_ui.html");

struct State {
    saved: Config,
    api: Option<Box<dyn DesktopApi>>,
}

impl State {
    fn api(&mut self) -> Result<&dyn DesktopApi> {
        if self.api.is_none() {
            self.api = Some(desktop::open()?);
        }
        Ok(self.api.as_deref().unwrap())
    }
}

fn title(tr: &I18n) -> String {
    format!("{} — {}", tr.t("app.name", &[]), tr.t("settings.title", &[]))
}

fn tray_exe() -> std::path::PathBuf {
    std::env::current_exe().unwrap_or_default()
}

fn open_with(program: Option<&str>, target: &str) {
    let t = winutil::wide(target);
    unsafe {
        match program {
            Some(p) => {
                let p = winutil::wide(p);
                ShellExecuteW(None, w!("open"), PCWSTR(p.as_ptr()), PCWSTR(t.as_ptr()), PCWSTR::null(), SW_SHOWNORMAL);
            }
            None => {
                ShellExecuteW(None, w!("open"), PCWSTR(t.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
            }
        }
    }
}

fn desktops(st: &mut State) -> Result<Value> {
    let api = st.api()?;
    let cur = api.current_index()?;
    Ok(json!(api
        .list()?
        .into_iter()
        .map(|d| json!({"n": d.index + 1, "id": desktop::guid_string(&d.id), "name": d.name, "current": d.index == cur}))
        .collect::<Vec<_>>()))
}

/// Status of each shortcut: "off", "ours" (held by the running tray app),
/// "ok", "taken" or "invalid:<why>". A `{n}` shortcut is checked for 1..9.
fn check(st: &State, hotkeys: &Value) -> Value {
    let saved = serde_json::to_value(&st.saved.hotkeys).unwrap_or(json!({}));
    let tray_running = winutil::tray_window().is_some();
    let mut out = serde_json::Map::new();
    for (key, v) in hotkeys.as_object().into_iter().flatten() {
        let text = v.as_str().unwrap_or("").trim().to_string();
        let status = if text.is_empty() {
            "off".to_string()
        } else if tray_running && saved.get(key).and_then(|s| s.as_str()) == Some(text.as_str()) {
            "ours".to_string()
        } else {
            let combos: Vec<String> = if text.contains("{n}") {
                (1..=9).map(|n| text.replace("{n}", &n.to_string())).collect()
            } else {
                vec![text.clone()]
            };
            let mut status = "ok".to_string();
            for c in combos {
                match hotkey::parse(&c) {
                    Err(e) => {
                        status = format!("invalid:{e}");
                        break;
                    }
                    Ok((mods, vk)) => unsafe {
                        if RegisterHotKey(None, 0xB000, mods, vk).is_ok() {
                            let _ = UnregisterHotKey(None, 0xB000);
                        } else {
                            status = "taken".into();
                        }
                    },
                }
            }
            status
        };
        out.insert(key.clone(), json!(status));
    }
    Value::Object(out)
}

fn load(st: &mut State) -> Result<Value> {
    let (cfg, err) = Config::load();
    st.saved = cfg.clone();
    let tr = I18n::new(&cfg.language);
    Ok(json!({
        "config": cfg,
        "defaults": Config::default(),
        "configError": err,
        "lang": tr.lang,
        "texts": tr.all(),
        "systemLang": i18n::system_language(),
        "langs": i18n::available(),
        "startup": winutil::startup_enabled(),
        "canUndoTidy": mdcore::tidy::last(&winutil::data_dir()).is_some(),
        "trayRunning": winutil::tray_window().is_some(),
        "version": env!("CARGO_PKG_VERSION"),
        "paths": {
            "config": config::path(),
            "log": winutil::data_dir().join("log.txt"),
            "groupsDefault": winutil::groups_root(""),
        },
        "desktops": desktops(st).unwrap_or(json!([])),
        "items": items(),
    }))
}

/// The desktop's files and folders, for "Shortcuts per desktop".
fn items() -> Value {
    let list = mdcore::icons::desktop_items(&winutil::desktop_dir(), &winutil::data_dir());
    json!(list.into_iter().map(|(name, folder)| json!({"name": name, "folder": folder})).collect::<Vec<_>>())
}

fn handle(st: &mut State, msg: &str) -> Value {
    let v: Value = serde_json::from_str(msg).unwrap_or(json!({}));
    let a = &v["args"];
    let n = || -> Result<usize> {
        let n = a["n"].as_u64().ok_or_else(|| anyhow!("no desktop number"))? as usize;
        if n == 0 {
            bail!("desktops are numbered from 1");
        }
        Ok(n - 1)
    };
    let r: Result<Value> = match v["cmd"].as_str().unwrap_or("") {
        "load" => load(st),
        "texts" => {
            let tr = I18n::new(a["lang"].as_str().unwrap_or("auto"));
            Ok(json!({"lang": tr.lang, "texts": tr.all()}))
        }
        "save" => (|| {
            let cfg: Config = serde_json::from_value(a["config"].clone())?;
            cfg.save();
            st.saved = cfg;
            Ok(json!({"trayRunning": winutil::tell_tray(winutil::WM_MD_RELOAD)}))
        })(),
        "check" => Ok(check(st, &a["hotkeys"])),
        // Tidy with the settings on screen (saved or not).
        "tidy_preview" | "tidy_run" => (|| {
            let cfg: Config = serde_json::from_value(a["config"].clone())?;
            let tr = I18n::new(&cfg.language);
            let (root, moves) = mdcore::tidy::plan_for(&cfg, &tr)?;
            let s = if v["cmd"] == "tidy_run" {
                let s = mdcore::tidy::apply(&root, &moves, &winutil::data_dir())?;
                for e in &s.errors {
                    winutil::log(&format!("tidy: {e}"));
                }
                s
            } else {
                mdcore::tidy::summarize(&root, &moves)
            };
            Ok(json!({"summary": s, "canUndo": mdcore::tidy::last(&winutil::data_dir()).is_some()}))
        })(),
        "tidy_undo" => mdcore::tidy::undo_last(&winutil::data_dir()).map(|(n, left)| {
            for e in &left {
                winutil::log(&format!("undo: {e}"));
            }
            json!({"restored": n, "left": left.len(), "canUndo": mdcore::tidy::last(&winutil::data_dir()).is_some()})
        }),
        "pause" => Ok(json!(winutil::tell_tray(winutil::WM_MD_PAUSE))),
        "resume" => Ok(json!(winutil::tell_tray(winutil::WM_MD_RESUME))),
        "startup" => winutil::set_startup(a["on"].as_bool().unwrap_or(false), &tray_exe())
            .map(|_| json!(winutil::startup_enabled())),
        "desktops" => desktops(st),
        "items" => Ok(items()),
        "rename" => (|| {
            let i = n()?;
            st.api()?.rename(i, a["name"].as_str().unwrap_or("").trim())?;
            desktops(st)
        })(),
        "remove" => (|| {
            let i = n()?;
            st.api()?.remove(i)?;
            desktops(st)
        })(),
        "create" => (|| {
            st.api()?.create()?;
            desktops(st)
        })(),
        "open" => {
            match a["what"].as_str().unwrap_or("") {
                "config" => open_with(Some("notepad.exe"), &config::path().to_string_lossy()),
                "log" => open_with(Some("notepad.exe"), &winutil::data_dir().join("log.txt").to_string_lossy()),
                "folder" => open_with(None, &winutil::data_dir().to_string_lossy()),
                "groups" => {
                    let root = winutil::groups_root(a["path"].as_str().unwrap_or(""));
                    let _ = std::fs::create_dir_all(&root);
                    open_with(None, &root.to_string_lossy());
                }
                _ => {}
            }
            Ok(json!(true))
        }
        other => Err(anyhow!("unknown command {other}")),
    };
    match r {
        Ok(data) => json!({"id": v["id"], "ok": true, "data": data}),
        Err(e) => {
            winutil::log(&format!("settings: {e:#}"));
            json!({"id": v["id"], "ok": false, "error": format!("{e:#}")})
        }
    }
}

/// `section`: the page to open on (general, tray, shortcuts, desktops, groups, about).
/// A page asked for by a second start while the window is open.
fn section_file() -> std::path::PathBuf {
    winutil::data_dir().join("settings-section.txt")
}

pub fn run(section: Option<String>) {
    let (cfg, _) = Config::load();
    let tr = I18n::new(&cfg.language);
    let title = title(&tr);
    unsafe {
        // One settings window: a second start brings the first to the front.
        let _m = CreateMutexW(None, false, w!("Local\\MultiDesktop.Settings"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // The open window reads this when it gets the focus.
            if let Some(s) = &section {
                let _ = std::fs::write(section_file(), s);
            }
            let t = winutil::wide(&title);
            if let Ok(h) = FindWindowW(PCWSTR::null(), PCWSTR(t.as_ptr())) {
                let _ = SetForegroundWindow(h);
            }
            return;
        }
        std::mem::forget(_m);
    }

    let event_loop = EventLoopBuilder::<String>::with_user_event().build();
    // The window thread is single-threaded COM (WebView2 needs it); this is
    // a no-op if tao already did it.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let window = match WindowBuilder::new()
        .with_title(&title)
        .with_inner_size(LogicalSize::new(900.0, 600.0))
        .with_min_inner_size(LogicalSize::new(640.0, 460.0))
        .build(&event_loop)
    {
        Ok(w) => w,
        Err(e) => return winutil::log(&format!("settings window: {e}")),
    };
    let proxy = event_loop.create_proxy();
    let webview = match wry::WebViewBuilder::new()
        .with_html(UI)
        .with_initialization_script(&format!(
            "window.__section = {};",
            serde_json::to_string(&section.unwrap_or_default()).unwrap_or_default()
        ))
        .with_ipc_handler(move |req| {
            let _ = proxy.send_event(req.body().clone());
        })
        .build(&window)
    {
        Ok(w) => w,
        Err(e) => {
            let msg = format!("settings page: {e} (is WebView2 installed?)");
            winutil::log(&msg);
            return;
        }
    };

    let mut st = State { saved: cfg, api: None };
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(msg) => {
                let reply = handle(&mut st, &msg);
                let _ = webview.evaluate_script(&format!("window.__reply({reply})"));
            }
            Event::WindowEvent { event: WindowEvent::Focused(true), .. } => {
                if let Ok(s) = std::fs::read_to_string(section_file()) {
                    let _ = std::fs::remove_file(section_file());
                    let s = serde_json::to_string(s.trim()).unwrap_or_default();
                    let _ = webview.evaluate_script(&format!("window.__goto && window.__goto({s})"));
                }
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                // Never leave the tray app without its shortcuts.
                winutil::tell_tray(winutil::WM_MD_RESUME);
                *flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
}
