//! The "Desktops" tab of the search box: every desktop with how many
//! windows it has, and under each one (opened with → or a click on ▸) its
//! windows. Enter on a desktop goes there; Enter on a window goes to its
//! desktop and brings the window up, wherever it is.
//!
//! Typing filters: desktops whose name matches, and windows whose title or
//! program matches (shown under their desktop, opened). Pure: the windows
//! are read by the tray app.

use crate::search::score;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct Desk {
    pub name: String,
    pub current: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Win {
    pub hwnd: isize,
    pub title: String,
    /// The program's file, for its icon and name.
    pub exe: PathBuf,
    /// `None`: pinned, shown on every desktop.
    pub desktop: Option<usize>,
}

impl Win {
    /// "chrome" for `C:\…\chrome.exe`.
    pub fn program(&self) -> String {
        self.exe.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

/// One row of the tab. `Desk(None)` is the "on every desktop" group (pinned windows).
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Desk { index: Option<usize>, count: usize, open: bool },
    /// Index in the windows list.
    Win(usize),
}

/// The rows for `query`, desktops in order then the pinned group (only if
/// it has windows). `open`: the groups opened by the user (`None` = pinned).
pub fn rows(desks: &[Desk], wins: &[Win], open: &[Option<usize>], query: &str) -> Vec<Row> {
    let q = query.trim();
    let mut groups: Vec<(Option<usize>, &str)> = desks.iter().enumerate().map(|(i, d)| (Some(i), d.name.as_str())).collect();
    if wins.iter().any(|w| w.desktop.is_none()) {
        groups.push((None, ""));
    }
    let mut out = Vec::new();
    for (index, name) in groups {
        let mine: Vec<usize> = (0..wins.len()).filter(|&i| wins[i].desktop == index).collect();
        let count = mine.len();
        if q.is_empty() {
            let is_open = open.contains(&index);
            out.push(Row::Desk { index, count, open: is_open });
            if is_open {
                out.extend(mine.into_iter().map(Row::Win));
            }
            continue;
        }
        let hits: Vec<usize> = mine
            .into_iter()
            .filter(|&i| score(q, &wins[i].title).is_some() || score(q, &wins[i].program()).is_some())
            .collect();
        let name_hit = index.is_some() && score(q, name).is_some();
        if name_hit || !hits.is_empty() {
            out.push(Row::Desk { index, count, open: !hits.is_empty() });
            out.extend(hits.into_iter().map(Row::Win));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(title: &str, exe: &str, desktop: Option<usize>) -> Win {
        Win { hwnd: 0, title: title.into(), exe: PathBuf::from(format!("C:\\p\\{exe}.exe")), desktop }
    }

    #[test]
    fn groups_counts_and_filters() {
        let desks = vec![Desk { name: "Desktop 1".into(), current: true }, Desk { name: "Work".into(), current: false }];
        let wins = vec![win("Inbox - Mail", "outlook", Some(1)), win("README.md - Code", "Code", Some(0)), win("Music", "spotify", None), win("Docs", "chrome", Some(1))];

        // Closed: one row per desktop with its count, then the pinned group.
        assert_eq!(
            rows(&desks, &wins, &[], ""),
            [Row::Desk { index: Some(0), count: 1, open: false }, Row::Desk { index: Some(1), count: 2, open: false }, Row::Desk { index: None, count: 1, open: false }]
        );
        // Opened: its windows follow it.
        let r = rows(&desks, &wins, &[Some(1)], "");
        assert_eq!(r[1..4], [Row::Desk { index: Some(1), count: 2, open: true }, Row::Win(0), Row::Win(3)]);
        // Typing: matching windows under their desktop, by title or program.
        assert_eq!(rows(&desks, &wins, &[], "chro"), [Row::Desk { index: Some(1), count: 2, open: true }, Row::Win(3)]);
        assert_eq!(rows(&desks, &wins, &[], "mail"), [Row::Desk { index: Some(1), count: 2, open: true }, Row::Win(0)]);
        // A desktop's name matches too (closed: no window matched).
        assert_eq!(rows(&desks, &wins, &[], "work"), [Row::Desk { index: Some(1), count: 2, open: false }]);
        assert!(rows(&desks, &wins, &[], "zzz").is_empty());
    }
}
