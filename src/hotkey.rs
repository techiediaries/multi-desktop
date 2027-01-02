//! Shortcut strings ("ctrl+win+alt+3") → what RegisterHotKey needs, and the
//! list of actions they trigger.

use crate::config::Hotkeys;
use anyhow::{bail, Result};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    GoTo(usize),
    MoveFollow(usize),
    MoveTo(usize),
    Next,
    Prev,
    MoveNext,
    MovePrev,
    TogglePin,
    NewDesktop,
    ToggleTray,
    GroupsMenu,
    ToggleIcons,
    Launcher,
    Run,
    Desktops,
}

/// (modifiers, virtual key)
pub fn parse(s: &str) -> Result<(HOT_KEY_MODIFIERS, u32)> {
    let mut mods = HOT_KEY_MODIFIERS(0);
    let mut key = None;
    for part in s.split('+').map(|p| p.trim().to_ascii_lowercase()) {
        match part.as_str() {
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "alt" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            "win" | "super" => mods |= MOD_WIN,
            k => {
                if key.is_some() {
                    bail!("two keys in \"{s}\"");
                }
                key = Some(vk(k).ok_or_else(|| anyhow::anyhow!("unknown key \"{k}\" in \"{s}\""))?);
            }
        }
    }
    match key {
        Some(k) => Ok((mods | MOD_NOREPEAT, k)),
        None => bail!("no key in \"{s}\""),
    }
}

fn vk(k: &str) -> Option<u32> {
    let b = k.as_bytes();
    if b.len() == 1 && (b[0].is_ascii_digit() || b[0].is_ascii_lowercase()) {
        return Some(b[0].to_ascii_uppercase() as u32); // VK_0..9, VK_A..Z
    }
    if let Some(n) = k.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        if (1..=24).contains(&n) {
            return Some(VK_F1.0 as u32 + n - 1);
        }
    }
    let v = match k {
        "left" => VK_LEFT,
        "right" => VK_RIGHT,
        "up" => VK_UP,
        "down" => VK_DOWN,
        "home" => VK_HOME,
        "end" => VK_END,
        "pageup" => VK_PRIOR,
        "pagedown" => VK_NEXT,
        "space" => VK_SPACE,
        "tab" => VK_TAB,
        "enter" => VK_RETURN,
        _ => return None,
    };
    Some(v.0 as u32)
}

/// For people: "ctrl+win+alt+{n}" with n = 3 → "Ctrl+Win+Alt+3". Empty if off.
pub fn pretty(s: &str, n: Option<usize>) -> String {
    if s.trim().is_empty() {
        return String::new();
    }
    s.split('+')
        .map(|p| match p.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" => "Ctrl".to_string(),
            "win" | "super" => "Win".into(),
            "alt" => "Alt".into(),
            "shift" => "Shift".into(),
            "left" => "←".into(),
            "right" => "→".into(),
            "up" => "↑".into(),
            "down" => "↓".into(),
            "{n}" => n.map(|n| n.to_string()).unwrap_or_else(|| "1…9".into()),
            k => {
                let mut c = k.chars();
                c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// Every (action, shortcut text) the config asks for, with `{n}` expanded.
pub fn bindings(h: &Hotkeys) -> Vec<(Action, String)> {
    let mut out = Vec::new();
    let mut per_desktop = |tpl: &str, make: fn(usize) -> Action| {
        if tpl.is_empty() {
            return;
        }
        for n in 1..=9 {
            out.push((make(n - 1), tpl.replace("{n}", &n.to_string())));
        }
    };
    per_desktop(&h.go_to, Action::GoTo);
    per_desktop(&h.move_follow, Action::MoveFollow);
    per_desktop(&h.move_to, Action::MoveTo);
    for (a, s) in [
        (Action::Next, &h.next),
        (Action::Prev, &h.prev),
        (Action::MoveNext, &h.move_next),
        (Action::MovePrev, &h.move_prev),
        (Action::TogglePin, &h.pin),
        (Action::NewDesktop, &h.new_desktop),
        (Action::ToggleTray, &h.toggle_tray),
        (Action::GroupsMenu, &h.groups),
        (Action::ToggleIcons, &h.toggle_icons),
        (Action::Launcher, &h.launcher),
        (Action::Run, &h.run),
        (Action::Desktops, &h.desktops),
    ] {
        if !s.is_empty() {
            out.push((a, s.clone()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_modifiers_and_keys() {
        let (m, k) = parse("ctrl+win+alt+3").unwrap();
        assert_eq!(m, MOD_CONTROL | MOD_WIN | MOD_ALT | MOD_NOREPEAT);
        assert_eq!(k, '3' as u32);
        assert_eq!(parse("Win+Alt+Right").unwrap().1, VK_RIGHT.0 as u32);
        assert_eq!(parse("alt+f4").unwrap().1, VK_F4.0 as u32);
        assert!(parse("ctrl+alt").is_err());
        assert!(parse("ctrl+banana").is_err());
    }

    #[test]
    fn pretty_for_menus() {
        assert_eq!(pretty("ctrl+win+alt+{n}", Some(3)), "Ctrl+Win+Alt+3");
        assert_eq!(pretty("ctrl+win+alt+{n}", None), "Ctrl+Win+Alt+1…9");
        assert_eq!(pretty("win+alt+shift+right", None), "Win+Alt+Shift+→");
        assert_eq!(pretty("win+alt+s", None), "Win+Alt+S");
        assert_eq!(pretty("alt+f4", None), "Alt+F4");
        assert_eq!(pretty("", None), "");
    }

    #[test]
    fn expands_one_shortcut_per_desktop() {
        let b = bindings(&Hotkeys::default());
        assert!(b.contains(&(Action::GoTo(2), "alt+3".into())));
        assert!(b.contains(&(Action::MoveFollow(2), "alt+shift+3".into())));
        assert_eq!(b.iter().filter(|(a, _)| matches!(a, Action::GoTo(_))).count(), 9);
        assert!(!b.iter().any(|(a, _)| matches!(a, Action::MoveTo(_)))); // off by default
    }
}
