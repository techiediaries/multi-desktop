# Changelog

## [0.12.0] - 2027-01-02

### Added
- The search box has three tabs (**Tab** / Shift+Tab or a click to change): Shortcuts, **Run** and **Desktops**.
- **Run** tab (**Win+Alt+Enter**, tray: *Run a program or script…*): type a program or script and its arguments; suggestions from the commands run before (`run-history.json`), your scripts (`%APPDATA%\multi-desktop\scripts`, plus `run_folders` in the config) and the PATH; unknown text runs as typed. → completes the name, Shift+Enter keeps the console open, Ctrl+Enter runs as administrator, .ps1 runs with PowerShell.
- **Desktops** tab (**Win+Alt+↓**, tray: *Desktops and windows…*): every desktop with its window count; → or ▸ lists its windows; Enter goes to the desktop, or to the window wherever it is. Typing filters desktops and windows.
- Ctrl+Enter opens a shortcut as administrator. `--run` and `--desktops` open the box on those tabs.
- A crash in the tray app is written to `log.txt`.

### Fixed
- A click on the row already chosen in the search box now opens it.

## [0.11.0] - 2027-01-02

### Added
- Search box for shortcuts (**Win+Alt+Space**, or *Search shortcuts…* in the tray menu): a panel at the top middle of the screen lists matching shortcuts as you type, with icons, from the desktop, the groups and the Start menu. ↑ ↓, Enter or click opens, Esc closes. Accent-insensitive; often-opened ones first; empty box shows recent ones.
- `multi-desktop.exe --search` opens only the search box.

## [0.10.0] - 2027-01-01

### Added
- Tray menu: **Recent shortcuts** (recently added on the desktop and in the groups; recently opened from the app's menus), a **Keyboard shortcuts** guide (every shortcut that is on, and the full guide), and **↻ Refresh** (settings, icons and desktop redrawn, menu opened again).
- `mdesk recent` prints the recent lists.

## [0.9.0] - 2026-12-31

### Added
- Help page in the settings window (and **Help and tips…** in the tray menu): what the app does, your current keys, the mouse, why nothing is lost, why it beats Windows alone.
- README: "Why use it instead of Windows alone".

### Changed
- Simpler buttons: Change / Turn off / Default for shortcuts (were symbols), "See what will move", "Put everything back", "Cancel changes", "Show all"; clearer notes on each page.

### Fixed
- Alt and Alt+Shift shortcuts: an unused key is tapped after the shortcut, so the program in front does not open its menu bar and the keyboard layout does not switch.
- Items hidden for other desktops come back when Windows shuts down or logs off (the app was ended without its cleanup).
- Tidy no longer moves items kept for some desktops (their setting was lost).
- "Shortcuts per desktop…" and "Help" from the tray open that page even when the settings window is already open.

## [0.8.0] - 2026-12-30

### Changed
- Default shortcuts, easier to remember: Alt+1…9 goes to desktop N, Alt+Shift+1…9 moves the active window there (were Ctrl+Win+Alt+1…9 and Ctrl+Win+Alt+Shift+1…9). Saved settings keep their own shortcuts.

### Added
- `mdesk hotkeys <shortcut>…` checks the shortcuts given.

### Fixed
- Broken characters in README.md and CHANGELOG.md.

## [0.7.0] - 2026-12-30

### Added
- Shortcuts per desktop: each file, folder or shortcut of the desktop can be shown on some desktops only (Settings › Shortcuts per desktop, also in the tray menu). Hidden on the others with a record, so it always comes back.

## [0.6.1] - 2026-12-28

### Added
- License: MIT OR Apache-2.0 (LICENSE-MIT, LICENSE-APACHE, Cargo.toml).

## [0.6.0] - 2026-12-28

### Added
- The tray menu shows each item's keyboard shortcut on the right (Win+Alt+→, Ctrl+Win+Alt+3…), read from the current settings.

## [0.5.0] - 2026-12-28

### Added
- Icons per desktop: show, hide all icons, or hide shortcuts only. Set in Settings › Desktops, the tray menu (Icons on this desktop) or with Win+Alt+H; re-applied on every switch, undone when the app quits.

## [0.4.0] - 2026-12-17

### Added
- Tidy the desktop: one click (tray menu, Settings › Shortcut groups, `mdesk tidy`) moves desktop items into subfolders of the groups folder, by letter, month added or type. Preview, and undo of the last tidy.

## [0.3.0] - 2026-12-17

### Added
- Settings window (Settings… in the tray menu, `mdesk settings`): language, start with Windows, tray icon and colors, label, shortcuts with a recorder and live status, desktop names, groups folder.
- `multi-desktop.exe --settings --section NAME` opens it on one section.

### Changed
- The tray menu has one Settings… item instead of Open settings file and Reload settings.

## [0.2.0] - 2026-12-17

### Added
- Shortcut groups menu: Win+Alt+S, or Shortcut groups in the tray menu, shows `Desktop\Groups` (setting `groups_folder`) as a cascading menu with subfolders and the items own icons; each level can be opened in Explorer.
- PLAN.md section 10: the shortcut groups plan, G1 to G6 by priority.

### Fixed
- A settings file saved with a UTF-8 BOM (PowerShell, some editors) was ignored and the defaults used.

## [0.1.0] - 2026-12-16

First prototype (PLAN.md P0 + P1, and the on-screen label from P2).

### Added
- Windows 10 virtual desktop layer behind one `DesktopApi` interface, ready for a Windows 11 version: list, switch, create, remove, rename, move any window, pin to all desktops.
- `mdesk spike` checks every call on the PC; passed on build 19045.
- Tray app: desktop number in a colored tray icon, tooltip, right-click menu, left click = next desktop. The icon can be hidden (Win+Alt+I).
- Shortcuts: go to desktop N, move the window and follow, previous/next with wrap-around, pin, new desktop. AZERTY-safe defaults.
- Short on-screen label with the desktop name on every change, however it was made.
- Settings in `%APPDATA%\multi-desktop\config.json`; texts in English and French, system language by default.
- Reconnects by itself when Explorer restarts.
- `mdesk` command line.
