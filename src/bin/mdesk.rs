//! mdesk: command line for Multi-Desktop. Desktop numbers start at 1.

use anyhow::{anyhow, bail, Context, Result};
use mdcore::desktop::{self, guid_string, DesktopApi};
use mdcore::{config::Config, hotkey, i18n::I18n, winutil};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Console::GetConsoleWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};

const HELP: &str = "mdesk — Multi-Desktop command line

  mdesk list                 desktops (* = current)
  mdesk current              number of the current desktop
  mdesk go N | next | prev   switch desktop
  mdesk new                  create a desktop
  mdesk remove [N]           remove desktop N (default: current)
  mdesk rename N NAME        rename desktop N
  mdesk windows              app windows and their desktop
  mdesk move N [HWND]        move a window (default: this console) to desktop N
  mdesk pin [HWND]           show a window on all desktops (again: unpin)
  mdesk spike [--full]       check the Windows API on this PC
  mdesk hotkeys              check which shortcuts can be registered
  mdesk settings             open the settings window
  mdesk tidy [--preview] [--by letter|month|type] [--files] [--folders]
                             tidy the desktop into the groups folder
  mdesk tidy --undo          undo the last tidy
  mdesk recent               the recent shortcuts the tray menu shows
  mdesk version";

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

fn num(s: Option<&String>) -> Result<usize> {
    let n: usize = s.ok_or_else(|| anyhow!("a desktop number is needed"))?.parse().context("not a number")?;
    if n == 0 {
        bail!("desktops are numbered from 1");
    }
    Ok(n - 1)
}

fn hwnd_arg(s: Option<&String>) -> Result<HWND> {
    match s {
        Some(s) => {
            let v = if let Some(h) = s.strip_prefix("0x") { isize::from_str_radix(h, 16)? } else { s.parse()? };
            Ok(HWND(v as *mut _))
        }
        None => Ok(unsafe { GetConsoleWindow() }),
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("help");
    match cmd {
        "help" | "-h" | "--help" => {
            println!("{HELP}");
            return Ok(());
        }
        "version" | "--version" => {
            println!("mdesk {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        "hotkeys" => return hotkeys(&args[1..]),
        "recent" => {
            let cfg = Config::load().0;
            let root = mdcore::winutil::groups_root(&cfg.groups_folder);
            println!("Recently added:");
            for p in mdcore::recent::added(&mdcore::winutil::desktop_dir(), &root, 8) {
                println!("  {}", p.display());
            }
            println!("Recently opened (from Multi-Desktop's menus):");
            for p in mdcore::recent::opened(&mdcore::winutil::data_dir(), 8) {
                println!("  {}", p.display());
            }
            return Ok(());
        }
        "settings" => {
            let exe = std::env::current_exe()?.with_file_name("multi-desktop.exe");
            std::process::Command::new(&exe).arg("--settings").spawn().with_context(|| format!("cannot start {}", exe.display()))?;
            return Ok(());
        }
        _ => {}
    }
    mdcore::init_com()?;
    if cmd == "tidy" {
        return tidy(&args);
    }
    let api = desktop::open()?;
    let tr = I18n::new(&Config::load().0.language);
    let name = |i: usize, n: &Option<String>| {
        n.clone().unwrap_or_else(|| tr.t("desktop.default", &[("n", &(i + 1).to_string())]))
    };
    match cmd {
        "list" => {
            let cur = api.current_index()?;
            for d in api.list()? {
                let mark = if d.index == cur { '*' } else { ' ' };
                println!("{mark} {}  {}", d.index + 1, name(d.index, &d.name));
            }
        }
        "current" => println!("{}", api.current_index()? + 1),
        "go" => switch(&*api, num(args.get(1))?)?,
        "next" | "prev" => {
            let (cur, n) = (api.current_index()?, api.count()?);
            let to = if cmd == "next" { (cur + 1) % n } else { (cur + n - 1) % n };
            switch(&*api, to)?;
        }
        "new" => println!("created desktop {}", api.create()? + 1),
        "remove" => {
            let i = match args.get(1) {
                Some(_) => num(args.get(1))?,
                None => api.current_index()?,
            };
            api.remove(i)?;
            println!("removed desktop {}", i + 1);
        }
        "rename" => {
            let i = num(args.get(1))?;
            let new_name = args[2..].join(" ");
            if new_name.is_empty() {
                bail!("a name is needed");
            }
            api.rename(i, &new_name)?;
        }
        "windows" => {
            for h in winutil::app_windows() {
                let where_ = if api.is_window_pinned(h).unwrap_or(false) {
                    "all".to_string()
                } else {
                    match api.window_desktop(h) {
                        Ok(Some(i)) => (i + 1).to_string(),
                        _ => "?".into(),
                    }
                };
                println!("0x{:08X}  {:>3}  {}", h.0 as usize, where_, winutil::window_title(h));
            }
        }
        "move" => {
            let i = num(args.get(1))?;
            api.move_window(hwnd_arg(args.get(2))?, i)?;
        }
        "pin" => {
            let h = hwnd_arg(args.get(1))?;
            let now = !api.is_window_pinned(h)?;
            api.set_window_pinned(h, now)?;
            println!("{}", if now { "pinned to all desktops" } else { "unpinned" });
        }
        "spike" => spike(&*api, args.iter().any(|a| a == "--full"))?,
        _ => bail!("unknown command \"{cmd}\" (mdesk help)"),
    }
    Ok(())
}

fn tidy(args: &[String]) -> Result<()> {
    let (mut cfg, _) = Config::load();
    let tr = I18n::new(&cfg.language);
    if args.iter().any(|a| a == "--undo") {
        let (n, left) = mdcore::tidy::undo_last(&winutil::data_dir())?;
        println!("{}", tr.t("tidy.undone", &[("n", &n.to_string())]));
        for e in left {
            println!("  not restored: {e}");
        }
        return Ok(());
    }
    if let Some(i) = args.iter().position(|a| a == "--by") {
        cfg.tidy.mode = args.get(i + 1).cloned().unwrap_or_default();
    }
    cfg.tidy.include_files |= args.iter().any(|a| a == "--files");
    cfg.tidy.include_folders |= args.iter().any(|a| a == "--folders");
    let (root, moves) = mdcore::tidy::plan_for(&cfg, &tr)?;
    let s = if args.iter().any(|a| a == "--preview") {
        mdcore::tidy::summarize(&root, &moves)
    } else {
        mdcore::tidy::apply(&root, &moves, &winutil::data_dir())?
    };
    println!("{} → {}", s.moved, root.display());
    for (bucket, n) in &s.buckets {
        println!("  {bucket:<14} {n}");
    }
    for e in &s.errors {
        println!("  error: {e}");
    }
    Ok(())
}

fn switch(api: &dyn DesktopApi, i: usize) -> Result<()> {
    winutil::focus_taskbar();
    api.switch_to(i)?;
    winutil::focus_top_window(api);
    Ok(())
}

/// P0: every call the app needs, on this PC. `--full` also creates a
/// desktop, switches to it and back, renames it and removes it.
fn spike(api: &dyn DesktopApi, full: bool) -> Result<()> {
    let mut fails = 0;
    let mut check = |what: &str, r: Result<String>| match r {
        Ok(s) => println!("PASS  {what}: {s}"),
        Err(e) => {
            fails += 1;
            println!("FAIL  {what}: {e:#}");
        }
    };
    check("build", Ok(format!("{} → backend {}", desktop::windows_build(), api.backend_name())));
    check("capabilities", Ok(format!("{:?}", api.capabilities())));
    check("language", Ok(mdcore::i18n::system_language()));
    check("count", api.count().map(|n| n.to_string()));
    check(
        "list",
        api.list().map(|l| {
            l.iter()
                .map(|d| format!("{}={}{}", d.index + 1, guid_string(&d.id), d.name.as_ref().map(|n| format!(" \"{n}\"")).unwrap_or_default()))
                .collect::<Vec<_>>()
                .join(", ")
        }),
    );
    let cur = api.current_index();
    check("current", cur.as_ref().map(|i| (i + 1).to_string()).map_err(|e| anyhow!("{e:#}")));
    let wins = winutil::app_windows();
    check("app windows", Ok(wins.len().to_string()));
    if let Some(&h) = wins.first() {
        let t = winutil::window_title(h);
        check("window desktop", api.window_desktop(h).map(|d| format!("\"{t}\" → {:?}", d.map(|i| i + 1))));
        check("window pinned", api.is_window_pinned(h).map(|p| p.to_string()));
        check("window on current", Ok(api.is_window_on_current(h).to_string()));
    }
    if full {
        let back = cur.unwrap_or(0);
        let before = api.count()?;
        let created = api.create();
        check("create", created.as_ref().map(|i| format!("desktop {}", i + 1)).map_err(|e| anyhow!("{e:#}")));
        if let Ok(new) = created {
            check("rename", api.rename(new, "mdesk spike").map(|_| "ok".into()));
            check(
                "name read back",
                api.list().map(|l| format!("{:?}", l.get(new).and_then(|d| d.name.clone()))),
            );
            check("switch to new", api.switch_to(new).map(|_| "ok".into()));
            std::thread::sleep(std::time::Duration::from_millis(900));
            check("current is new", api.current_index().map(|i| format!("{} (expected {})", i + 1, new + 1)));
            check("switch back", api.switch_to(back).map(|_| "ok".into()));
            std::thread::sleep(std::time::Duration::from_millis(600));
            check("remove", api.remove(new).map(|_| "ok".into()));
            check("count after", api.count().map(|n| format!("{n} (expected {before})")));
        }
    }
    println!("{}", if fails == 0 { "ALL PASS" } else { "SOME FAILED" });
    Ok(())
}

/// Tries each candidate shortcut with RegisterHotKey and releases it.
/// Which shortcuts are free on this PC: the defaults and a few others, or
/// only the ones given (`mdesk hotkeys alt+1 win+f1`).
fn hotkeys(only: &[String]) -> Result<()> {
    if !only.is_empty() {
        return check_hotkeys(only);
    }
    let mut candidates: Vec<String> =
        hotkey::bindings(&Config::default().hotkeys).into_iter().map(|(_, s)| s).collect();
    candidates.extend(
        ["win+alt+1", "ctrl+alt+1", "ctrl+win+1", "win+alt+m", "win+alt+g", "win+alt+s", "win+alt+d", "win+alt+space"]
            .map(String::from),
    );
    check_hotkeys(&candidates)
}

fn check_hotkeys(candidates: &[String]) -> Result<()> {
    for (i, s) in candidates.iter().enumerate() {
        let (m, k) = hotkey::parse(s)?;
        let id = 100 + i as i32;
        match unsafe { RegisterHotKey(None, id, m, k) } {
            Ok(()) => {
                println!("free   {s}");
                unsafe { UnregisterHotKey(None, id)? };
            }
            Err(_) => println!("TAKEN  {s}"),
        }
    }
    Ok(())
}
