# Multi-Desktop — Plan

An advanced virtual desktop manager for Windows 10 that adds what Windows leaves out.

Status: **prototype 0.1.0** (2026-12-16): P0 and P1 done, plus the on-screen label from P2. See README.md. Owner decisions are in section 7. Section 9 gives the phase order; it replaces the order in section 5.

Changes from this plan in the prototype:
- The `winvd` crate now supports only Windows 11 24H2, so the Windows 10 layer is our own code (`src/desktop/win10.rs`), behind `DesktopApi` as planned.
- No Tauri yet: the tray, menu and label are plain Win32 (smaller, more native). Tauri comes with the settings window (P4).
- Desktop changes are noticed by a 250 ms check, not by the shell's event interface (simpler; catches every kind of switch).
- `mdesk` calls the desktop API directly, not through the running app.
- Shortcuts avoid Ctrl+Alt (AltGr on AZERTY) and Win+Alt+digits (taken by Windows).
- P4 settings window done early (0.3.0, owner 2026-12-17), with wry + tao instead of full Tauri: same WebView2, much less weight.

---

## 1. This machine

| Item | Value |
|---|---|
| Windows | 10 Pro **22H2**, build **19045.2006** |
| Screens | 1 (Intel UHD 620) |
| Virtual desktops in use | 3 |
| Tools present | Rust 1.99 (msvc), WebView2 152, Node 22, .NET runtime (no SDK), git |

The build matters: the desktop API that Windows uses itself is undocumented, and its COM IDs change between builds.
On Windows 10 (19041–19045) they no longer change, so one build target is enough. Windows 11 support can come later.

---

## 2. What Windows 10 already does

| Feature | How |
|---|---|
| Create / close desktops | Win+Ctrl+D, Win+Ctrl+F4, Task View |
| Switch to next / previous | Win+Ctrl+← / →, 4-finger swipe |
| Overview | Task View (Win+Tab), small thumbnails |
| Move a window | Drag in Task View, or right-click → Move to |
| Pin a window or app to all desktops | Right-click in Task View |
| Rename desktops | Task View (since 2004) |
| Desktops survive a restart | Yes, but the windows do not come back |
| Taskbar / Alt+Tab per desktop | Settings → Multitasking |

## 3. What is missing

Windows 11 has some of these (marked W11). The rest are in no version of Windows.

| # | Missing feature | W11 | Value |
|---|---|---|---|
| 1 | Hotkey to jump to desktop N (Win+1..9 style) | – | High |
| 2 | Hotkey to send the active window to desktop N (and follow it) | – | High |
| 3 | Desktop number / name shown in the tray, and a short on-screen label on switch | – | High |
| 4 | App rules: "VS Code always opens on desktop 2" | – | High |
| 5 | Wallpaper per desktop | W11 | Medium |
| 6 | Reorder desktops | W11 | Low |
| 7 | Wrap around (last → first) | – | Low |
| 8 | Switch with the mouse wheel on the tray icon, or by touching a screen edge | – | Medium |
| 9 | Layouts: save the desktops with their apps, and open them again after a restart | – | High |
| 10 | Big overview grid with every desktop and its windows, drag to move | – | Medium |
| 11 | Instant switch (no slide animation) | – | Medium |
| 12 | Command line and scripting (`mdesk go 3`, `mdesk move 2`) | – | Medium |
| 13 | Remember which window had focus on each desktop | – | Low |
| 14 | Desktop "profiles" (Work / Study / Free time) that change the set of desktops | – | Medium |
| 15 | Separate desktops per monitor | – | Out of scope (see risks) |

Reference tools with some of these: MScholtes VirtualDesktop (CLI), VirtualDesktopManager, Dexpot (old), komorebi / GlazeWM (tiling with workspaces), macOS Mission Control, KDE Activities.

---

## 4. Approach

- **Language: Rust.** Already installed; small, fast, no runtime to ship. The `winvd` crate wraps the undocumented desktop API for Windows 10 and 11.
- **UI: Tauri 2** on the WebView2 already installed, with plain HTML/JS (no build step) for the settings and the overview.
- **One background program** in the tray: global hotkeys, rules, desktop-change events. The UI windows open only when asked.
- **Config:** one JSON file in `%APPDATA%\multi-desktop\config.json`, editable by hand and by the settings window.
- **Real Windows desktops**, not fake ones (no hiding windows ourselves): Task View, the taskbar and Alt+Tab keep working.

```
multi-desktop/
  core/        Rust: desktop API, hotkeys, rules, layouts (no UI)
  app/         Tauri: tray, settings, overview, on-screen label
  cli/         mdesk.exe (talks to the running app over a named pipe)
```

---

## 5. Phases

Each phase ends with something usable. One phase = one or more commits.

**P0 — Spike (half a day).** Prove the API on build 19045: list desktops, switch, move another program's window, pin, get the "desktop changed" event. If this fails, stop and rethink.

**P1 — Core + tray.** Tray icon showing the desktop number (#3). Hotkeys: go to N, send window to N, send-and-follow, next/prev with wrap (#1, #2, #7). Mouse wheel on the icon (#8). Start with Windows. Hotkeys set in the JSON file.

**P2 — Names, label, wallpaper.** On-screen label "2 · Code" on each switch (#3). Wallpaper per desktop, set on each switch (#5). Rename and reorder from the tray menu (#6).

**P3 — App rules.** Watch new windows; move them by process name, title or class to their desktop, or pin them to all (#4). Remember focus per desktop (#13).

**P4 — Settings window.** Edit hotkeys, names, wallpapers and rules without touching JSON.

**P5 — Overview.** Full-screen grid of all desktops with their windows (icons + titles, thumbnails where possible), drag a window to move it, click to go (#10).

**P6 — Layouts and profiles.** Save: desktops, names, and for each window its program, arguments and desktop. Restore after a restart (#9). Profiles switch between saved layouts (#14).

**P7 — CLI and polish.** `mdesk.exe` (#12), instant-switch option (#11), screen-edge switching (#8), installer (one exe + optional autostart).

---

## 6. Risks

| Risk | Plan |
|---|---|
| The undocumented API changes with a Windows update | Pin to Win10 IDs, check the build at start, show a clear message if unknown |
| Windows 11 later | `winvd` supports it; test when there is a W11 machine |
| Live thumbnails of other desktops: Windows hides those windows, so DWM may show nothing | Use icons + titles; keep a screenshot of each desktop taken when leaving it |
| Wallpaper flashes on switch | Accept a short flash, or set it just before the switch |
| Instant switch: Windows always animates | Try the known workaround (switch with the animation setting off); drop it if it misbehaves |
| Separate desktops per monitor: Windows switches all screens together | Out of scope (only possible by hiding windows ourselves, which breaks Task View) |
| Restoring apps: some apps reopen their own windows or ignore arguments | Best effort; retry and match the window by process for a few seconds |
| Hotkeys taken by Windows (Win+1..9 open taskbar apps) | Default to Ctrl+Alt+1..9 and Ctrl+Alt+Shift+1..9, all changeable |
| Build size and RAM (7.9 GB PC) | Rust release build once per phase; dev builds incremental |

---

## 7. Owner decisions (2026-12-04)

1. **Name:** Multi-Desktop, CLI `mdesk`.
2. **Windows 10 now, built so Windows 11 is easy to add later.** See 8.1.
3. **Order after P1:** the recommended one: rules (P3) → settings (P4) → layouts (P5) → overview (P6). Rules are cheap and used every day; layouts save the most time after a restart; the overview is the most work for the least daily use.
4. **Languages:** designed for several from the start, English shipped first. The app uses the system language by default. See 8.2.
5. **New:** random wallpaper and random background color (8.3), and settings to show or hide icons (8.4).

## 8. Design details from the decisions

### 8.1 Ready for Windows 11

- All desktop calls go through one Rust trait, `DesktopApi` (list, current, switch, create, remove, rename, move window, pin, events).
- `Win10Api` implements it now. `Win11Api` will be a second file later; nothing else changes.
- At start the app reads the build number and picks the implementation. Unknown build: a clear message, and the app runs without desktop features instead of crashing.
- Features only Windows 11 has natively (wallpaper per desktop, reorder) are behind a `capabilities()` check: on Windows 11 use the native one, on Windows 10 use ours.

### 8.2 Languages

- Every visible text is a key (`tray.desktop`, `settings.title`, …) looked up in `locales/<lang>.json`. No text written in the code.
- Default language = the Windows display language (`GetUserDefaultUILanguage`). If there is no file for it: English.
- A setting can force a language. Adding French or Arabic later = one new JSON file.
- The UI uses `dir="auto"` and logical CSS (start/end, not left/right), so Arabic (right to left) works without redesign.

### 8.3 Wallpaper and background, with randomness

Each desktop has a background mode:

| Mode | What it does |
|---|---|
| Image | One fixed image |
| Random image | A random image from a chosen folder |
| Color | One solid color |
| Random color | A random color (from a pleasant palette, or fully random) |
| Windows | Leave the Windows wallpaper alone |

When to pick a new random one: **every switch**, **once per day**, or **once per session** (setting). Option "never the same as last time". A tray menu item "New random background" re-rolls the current desktop now.
Random images can also be set for all desktops at once ("same folder, different picture on each desktop").

Goes in **P2** (with the per-desktop wallpaper).

### 8.4 Show / hide icons

| Setting | Where |
|---|---|
| Desktop icons shown or hidden, **per desktop** (e.g. hidden on "Focus", shown on "Files") | P2 |
| Tray icon shown or hidden. When hidden, the app keeps running; a hotkey (default Ctrl+Alt+M) and `mdesk settings` open the settings | P1 |
| Tray icon style: number, name initial, or color dot | P2 |
| On-screen label on switch: on / off, and how long | P2 |
| **Done in 0.5.0:** per desktop: show icons, hide all icons, or hide shortcuts only (settings, tray menu, Win+Alt+H) | — |
| **Done in 0.7.0:** shortcuts per desktop: each desktop item can be kept for some desktops only (Settings › Shortcuts per desktop) | — |

## 10. Shortcut groups (owner, 2026-12-17)

Organize desktop shortcuts in folders and subfolders. Always **real folders on disk** (default `Desktop\Groups`, setting `groups_folder`): Explorer, search and backups see them, and nothing is lost if the app is closed.

| Priority | Item | What | Effort |
|---|---|---|---|
| **G1 — done in 0.2.0** | Groups menu | Cascading menu of the Groups folder: subfolders as submenus, shortcuts with their own icons, "Open this folder" at the top of each level. From the tray menu and a shortcut (at the mouse). | Easy |
| G2 | Desktop boxes | Boxes on the wallpaper (behind windows, kept on Win+D), each showing one folder's icons. Click a subfolder to browse inside the box, with ← back and a path `Dev › Web`. Position and size saved. | Medium |
| G3 | Pop-out from a box | Hover or right-click a subfolder in a box → the G1 cascading menu. | Easy after G1 + G2 |
| G4 | Drag and drop, roll up | Drop files or shortcuts into a box (moves them into its folder); drag between boxes; double-click the title to roll the box up. | Medium |
| G5 | Boxes per virtual desktop | Each desktop shows its own set of boxes (ties to Multi-Desktop). | Medium |
| **G6a — done in 0.4.0** | Tidy the desktop | One click (tray, settings, `mdesk tidy`): desktop items into subfolders by letter, month added or type. Preview, saved record, undo. (Owner, 2026-12-17: wanted before G2.) | Easy |
| G6b | Auto-sort rules | Opt-in: new desktop shortcuts move into a group by rule as they appear (extension, name, target). Same record and undo. | Easy, but moves files on its own: last |

Order: G1 → G2 → G3 → G4 → G5 → G6.

## 9. Phases (updated order)

P0 spike → P1 core + tray (+ tray icon show/hide) → P2 names, label, backgrounds with randomness, desktop icons per desktop → P3 app rules → P4 settings window → P5 layouts and profiles → P6 overview → P7 CLI and polish.
The `DesktopApi` trait (8.1) and the locale lookup (8.2) are built in P0–P1, so they never need to be added later.
