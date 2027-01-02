# TODO — Multi-Desktop

Backlog, in order: one item = one commit (and a release when it is a feature).
The plan and the reasons are in `PLAN.md`. Each item says what it needs:
*tests only* (cargo test / build, no screen), *desktop* (run the app on this PC), *owner* (a decision first).

Done so far (v0.6.1): P0 spike, P1 core + tray, the label, settings window, groups menu (G1), tidy (G6a), icons per desktop, shortcuts in the tray menu, shortcuts per desktop (0.7.0), recent shortcuts + keys guide (0.10.0), search box (0.11.0), Run and Desktops tabs (0.12.0).

## Next

- [x] **T1 — Fix the mojibake in CHANGELOG.md** (`Settingsâ€¦` → `Settings…` in 0.3.0). *tests only*
- [ ] **T2 — Wallpaper per desktop** (PLAN P2, 8.3): a picture or a folder per desktop, set on each switch; Settings › Desktops picks it. *desktop*
- [ ] **T3 — Random wallpaper from a folder** (8.3): a new picture from the desktop's folder on each switch or once a day; setting "random: off / each switch / daily". *desktop*
- [ ] **T4 — App rules, core** (P3): a rule list in settings (process name, title contains, class → desktop N or "all desktops"); new windows are moved as they appear. Unit tests for the matching. *tests only* for the matcher, *desktop* for the window hook
- [ ] **T5 — App rules in the settings window**: add / edit / remove a rule, "pick a window" button that fills process and class. *desktop*
- [ ] **T6 — Remember focus per desktop** (#13): coming back to a desktop gives focus to the window that had it. *desktop*
- [ ] **T7 — Desktop boxes** (G2): one box on the wallpaper showing a group folder's icons, browse inside with a path and ← back; position and size saved. *desktop*
- [ ] **T8 — Pop-out from a box** (G3), then **drag and drop / roll up** (G4). *desktop*
- [ ] **T9 — Overview** (P5): full-screen grid of desktops with window icons and titles; click to go, drag to move. *desktop*
- [ ] **T10 — Layouts and profiles** (P6): save desktops, names and each window's program and desktop; restore after a restart. *desktop*
- [ ] **T11 — Polish** (P7): instant-switch option (#11), screen-edge switching, an installer (one exe + optional autostart). *desktop*
- [ ] **T12 — Auto-sort rules** (G6b, last: it moves files on its own). *owner* (confirm before starting)

- [ ] **T13 — Desktops tab: close a window** (Del on a window row asks it to close, WM_CLOSE) and move it to the desktop shown now (Ctrl+Enter). *desktop*
- [ ] **T14 — Run tab: refresh PATH** without restarting the app (read PATH from the registry at each open). *tests only*

## Owner

- [ ] **O1 — 1.0.0?** Only when the owner says the app is in real use.

## Analysis scan 2026-12-31

From a light scan (files, git, docs), not a code review: check each item before acting.

- [ ] No automated tests: move the settings and shortcut parsing out of `src/main.rs` and unit-test it (*tests only*)
- [ ] `src/main.rs` is about 800 lines: split tray, hotkeys and settings into modules (*tests only*)
