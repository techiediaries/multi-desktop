# Multi-Desktop

Adds what Windows 10's virtual desktops leave out: shortcuts to go to desktop N, move a window and follow it, the desktop number in the tray, and a short on-screen label on each switch. It drives **Windows' own desktops** (the ones Task View shows), not imitations. The full plan is in [PLAN.md](PLAN.md).

Version **0.12.0** (still 0.x: not called stable yet). Windows 10 2004–22H2 (builds 19041–19045).

## Why use it instead of Windows alone

Windows 10 already has virtual desktops (Task View, Win+Tab). Multi-Desktop keeps those same desktops and adds what is missing:

| You want to… | Windows alone | With Multi-Desktop |
|---|---|---|
| Go to desktop 5 | Ctrl+Win+→ four times, or Win+Tab and click | **Alt+5** |
| Take a window to desktop 3 | Win+Tab, right click the window, Move to, pick the desktop | **Alt+Shift+3** (you follow it) |
| Know which desktop you are on | Nothing on screen | The tray icon shows the number in the desktop color; a label shows the name on each switch |
| Different icons on each desktop | Impossible: one desktop folder for all | Hide all icons, or only shortcuts, per desktop; or choose the desktops each shortcut appears on |
| Keep a window on every desktop | Win+Tab, right click, "Show this window on all desktops" | **Win+Alt+P** |
| A cluttered desktop | Sort by hand | **Tidy** in one click into folders (by letter, month or type), with undo; a menu reaches every shortcut |
| Open a shortcut by name | Start menu search (apps only, not your desktop or folders) | **Win+Alt+Space**, type a few letters: desktop, groups and Start menu, with icons |
| Run a program or your own script with arguments | Win+R: no suggestions, no list of your scripts | **Win+Alt+Enter**: suggestions from the PATH, your scripts folder and what you ran before; keep the window open or run as admin |
| Find a window on another desktop | Win+Tab, look at each desktop in turn | **Win+Alt+↓**: every desktop with its number of windows; open one and pick a window, it takes you there |
| Loop from the last desktop to the first | No | Yes (setting) |

It is not an imitation: it drives the real Windows desktops, so Task View, Alt+Tab, the taskbar and Windows' own keys keep working, and if you quit it nothing changes. Hidden items always come back (on quit, at shutdown, after a crash).

## Run

```
cargo build --release
target\release\multi-desktop.exe     # tray app (one copy at a time)
target\release\mdesk.exe help        # command line
```

To start it with Windows: put a shortcut to `multi-desktop.exe` in `shell:startup`.

## Shortcuts (defaults)

| Shortcut | Action |
|---|---|
| Alt+1…9 | Go to desktop N |
| Alt+Shift+1…9 | Move the active window to desktop N and follow it |
| Win+Alt+← / → | Previous / next desktop (wraps around) |
| Win+Alt+Shift+← / → | Move the active window to the previous / next desktop and follow it |
| Win+Alt+P | Show the active window on all desktops (again: undo) |
| Win+Alt+N | New desktop |
| Win+Alt+I | Hide / show the tray icon |
| Win+Alt+S | Shortcut groups menu at the mouse |
| Win+Alt+H | Hide / show the icons on this desktop |
| Win+Alt+Space | Search box for shortcuts |
| Win+Alt+Enter | Search box, Run tab: programs and scripts |
| Win+Alt+↓ | Search box, Desktops tab: desktops and their windows |

Ctrl+Alt is not used because on AZERTY (and many other layouts) it is AltGr: Ctrl+Alt+3 types `#`. Win+Alt+1…9 and Win+Shift+1…9 are taken by Windows. After an Alt or Win shortcut the app taps an unused key (as AutoHotkey does), so releasing Alt does not open the menu bar of the program in front and Alt+Shift does not switch the keyboard layout. Alt+1…9 is easy to remember (Alt + the desktop number; add Shift to take the window along), but while Multi-Desktop runs, programs that use Alt+number themselves (for example the Office Quick Access Toolbar) do not get it: pick another one in Settings › Shortcuts if you need it. `mdesk hotkeys` shows which shortcuts are free on a PC; `mdesk hotkeys alt+1 win+f5` checks the ones you give.

Tray icon: left click = next desktop, right click = menu (shortcut groups, go to, move or pin the last active window, new, remove, hide icon, settings, quit). Each menu item shows its shortcut on the right, as set in Settings. The menu also has:

- **Recent shortcuts**: the 8 newest shortcuts on the desktop and in the groups folder (*Recently added*, by the date the file was created), and the 8 last opened from Multi-Desktop's menus (*Recently opened*, kept in `recent-opened.json`). Click one to open it. `mdesk recent` prints both lists.
- **Keyboard shortcuts**: every shortcut that is on, with its keys, and *Open the full guide…* (the Help page).
- **↻ Refresh**: reads the settings again, applies this desktop's icons, redraws the desktop, and opens the menu again with fresh lists.

## Search box

One panel at the top middle of the screen, with three tabs: **Shortcuts**, **Run** and **Desktops**. **Tab** goes to the next tab (Shift+Tab back), or click a tab. Each tab also has its own shortcut, and its own item in the tray menu.

### Shortcuts tab

**Win+Alt+Space** (or **Search shortcuts…** in the tray menu) opens the panel on this tab. Type a few letters: the matching shortcuts show as you type, with their icons and where they are. **↑ ↓** choose, **Enter** or a click opens, **Esc** or a click elsewhere closes; the same keys again also close it.

- It searches the desktop, the shared Public desktop, your groups folder (with subfolders) and the Start menu (yours and everyone's). The first one found with a name wins.
- Matching ignores case and accents. Best first: the name starts with what you typed, then a word starts with it, then it contains it, then its letters in order ("vsc" finds "Visual Studio Code"). Shortcuts you open often move up.
- Empty box: your recently opened shortcuts, then the recently added ones.
- **Ctrl+Enter** opens it as administrator.
- `multi-desktop.exe --search` opens only the search box (to start it from another program or a shortcut); `--run` and `--desktops` open it on those tabs.

Ctrl+Alt alone cannot be a shortcut (Windows needs a key with it), and on AZERTY it is AltGr, so the default is Win+Alt+Space; change it in Settings › Shortcuts.

### Run tab

**Win+Alt+Enter** (or **Run a program or script…** in the tray menu). Type a program or script name, then its arguments after a space, as in Win+R, but with suggestions:

- **Commands you ran before** (the whole line, arguments included; kept in `run-history.json`, the 50 last).
- **Your scripts**: `%APPDATA%\multi-desktop\scripts` (made the first time, with a read-me) and any folders you add to `run_folders` in `config.json`. Files: .bat .cmd .ps1 .py .pyw .vbs .js .exe .com .ahk, and shortcuts (.lnk .url). The row *Open my scripts folder* opens it.
- **Programs on the PATH** (notepad, git, code, ping…), once you type something.
- Text that matches no name can still run **as typed** (last row): Windows finds it like Win+R does (a full path, a web address, a program known to Windows).

Keys: **→** at the end of the text puts the chosen name in the field, to add arguments. **Enter** runs. **Shift+Enter** runs in a console window that stays open (to read the output). **Ctrl+Enter** runs as administrator. A `.ps1` runs with PowerShell (not opened in Notepad); a script starts in its own folder, the rest in your user folder.

### Desktops tab

**Win+Alt+↓** (or **Desktops and windows…** in the tray menu). Every desktop with its number of open windows; *you are here* marks the one you are on, and it is chosen when the panel opens. Windows pinned to all desktops are in their own group at the end.

- **→** (or a click on ▸) shows a desktop's windows under it, with their icons and program names; **←** hides them.
- **Enter** or a click on a desktop goes there. On a window, it goes to that window's desktop and brings the window up (restored if minimized), wherever it is.
- Typing filters: desktops whose name matches, and windows whose title or program matches (shown under their desktop), for example "chrome" or "invoice".

Win+Alt+D is taken by Windows (date and time), so the default is Win+Alt+↓: ← and → already go between desktops, ↓ lists them.

## Shortcut groups

Put folders, subfolders and shortcuts in `Desktop\Groups` (made on first use; setting `groups_folder` to use another folder). **Win+Alt+S**, or **Shortcut groups** in the tray menu, shows them as a cascading menu: subfolders open as submenus, every item has its own icon, and each level starts with "Open …" to open that folder in Explorer. They are real folders: nothing is lost if the app is closed. Boxes on the desktop come next (PLAN.md section 10).

### Tidy the desktop

One click — **Tidy the desktop** in the tray menu, **Tidy now** in Settings › Shortcut groups, or `mdesk tidy` — moves desktop items into subfolders of the groups folder:

| Sort | Folders |
|---|---|
| by letter | `A`, `B`, … `0-9`, `#` (accents folded: É → E) |
| by month added | `2026-11`, `2026-12`, … |
| by type | Shortcuts, Programs, Documents, Images, Videos, Music, Archives, Folders, Other |

Shortcuts always move; other files and folders only if switched on. The groups folder itself never moves, and nothing is overwritten (`name (2)`). Every tidy is saved in `%APPDATA%\multi-desktop\tidy-history`, and **Undo the last tidy** puts everything back. `mdesk tidy --preview` (or **Preview** in Settings) shows what would move without moving anything. Shortcuts on the shared Public desktop stay (moving them needs admin rights).

## Icons per desktop

Each desktop can **show** its icons, **hide all icons**, or **hide shortcuts only** (Settings › Desktops, the tray menu "Icons on this desktop", or Win+Alt+H). Windows has one desktop folder for all virtual desktops, so the app re-applies the choice on every switch, however the switch was made.

- Hide all: Explorer's own "Show desktop icons" switch. Your own setting is kept in `icons-base.txt` while icons are hidden, and put back when Multi-Desktop quits.
- Hide shortcuts only: your `.lnk` / `.url` files get the Hidden attribute. Exactly which ones is written in `hidden-shortcuts.json` before they are hidden, so they are always un-hidden (other desktops, quit, next start after a crash). Files you had hidden yourself stay hidden. Shortcuts of the shared Public desktop are not touched.

## Shortcuts per desktop

**Settings › Shortcuts per desktop** (or the tray menu) lists every file, folder and shortcut of your desktop with one box per desktop: tick where each one should appear. An item with no box ticked shows everywhere. On the other desktops the app gives the item the Hidden attribute, as "Hide shortcuts only" does, and keeps a record so it always comes back (when the app quits, after a crash, or when the desktop it belonged to is removed). Items on the shared Public desktop cannot be hidden. **Tidy** leaves items that are kept for some desktops where they are.

## Settings

**Settings…** in the tray menu (or `mdesk settings`, or `multi-desktop.exe --settings [--section shortcuts]`) opens the settings window: language, start with Windows, tray icon and colors, the label, every shortcut (**Change**, then press the keys; **Turn off**; **Default**; the line under each one says if it is free, in use, taken by another program or used twice), desktop names, shortcuts per desktop, the groups folder. **Save** applies the changes at once.

The **Help** page (also **Help and tips…** in the tray menu) explains the app inside the app: what it does, your current keys, the mouse, why nothing is lost, and why it beats Windows alone. Every page starts with a short note on how it works.

Everything is kept in `%APPDATA%\multi-desktop\config.json`, which can also be edited by hand (then Save in the window, or restart the app). A missing key takes its default.

| Key | Default | Meaning |
|---|---|---|
| `language` | `"auto"` | `auto` = the Windows display language; or `en`, `fr` |
| `show_tray` | `true` | Tray icon shown |
| `tray_style` | `"number"` | `number`, or `initial` (first letter of the desktop's name) |
| `wrap` | `true` | Next on the last desktop goes to the first |
| `osd`, `osd_ms` | `true`, `900` | On-screen label and how long it stays (ms) |
| `colors` | 8 colors | Tray icon and label color per desktop, repeating |
| `groups_folder` | `""` | Shortcut groups folder; empty = `Desktop\Groups` |
| `hotkeys.*` | see above | `{n}` = 1…9; `""` turns a shortcut off |

Errors go to `%APPDATA%\multi-desktop\log.txt`.

## Command line

```
mdesk list | current | go N | next | prev | new | remove [N] | rename N NAME
mdesk windows                 app windows and their desktop
mdesk move N [HWND]           move a window to desktop N
mdesk pin [HWND]              show a window on all desktops (again: unpin)
mdesk spike [--full]          check the Windows API on this PC
mdesk hotkeys                 check which shortcuts are free
mdesk settings                open the settings window
mdesk tidy [--preview] [--by letter|month|type] [--files] [--folders]
mdesk tidy --undo             undo the last tidy
mdesk recent                  the recent shortcuts the tray menu shows
```

## How it works

- `src/desktop/` — one interface, `DesktopApi`, for every Windows version. `win10.rs` uses the shell's own (undocumented) virtual desktop interfaces; `open()` picks the implementation from the build number, so Windows 11 is a second file later.
- `src/main.rs` — tray app: a hidden window for shortcuts, tray and menu; a 250 ms check notices desktop changes made any way (shortcuts, Win+Ctrl+arrows, Task View, touchpad) and reconnects if Explorer restarts.
- `src/osd.rs`, `src/icon.rs` — the label and the tray icon, drawn at run time.
- `src/groups.rs`, `src/groups_menu.rs` — the shortcut groups: reading the folders, and the cascading menu.
- `src/icons.rs` — icons per desktop: Explorer's show/hide switch and hidden shortcuts, with their records.
- `src/tidy.rs` — Tidy the desktop: plan, apply with a saved record, undo.
- `src/settings.rs`, `src/settings_ui.html` — the settings window: an HTML page in WebView2 (wry + tao, no Tauri), talking to Rust by messages; it tells the running tray app to reload, and to release its shortcuts while one is being recorded.
- `src/i18n.rs`, `locales/*.json` — texts by key; adding a language = one JSON file and one line.
- `src/bin/mdesk.rs` — command line.

`cargo test` runs the unit tests (shortcut parsing, every language has every key).

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT), at your option: the usual choice for Rust projects, and the same licenses as the libraries it uses (windows, wry, tao, serde, anyhow).

Unless you say otherwise, any contribution you submit for inclusion in this project is dual licensed as above, with no additional terms or conditions.
