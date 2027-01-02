//! Search box for shortcuts (Win+Alt+Space): what it can open and how a
//! typed text ranks them. Pure except `collect`, which reads folders.
//!
//! Ranking, best first: the name starts with the text, a word of the name
//! starts with it, the name contains it, its letters appear in order
//! ("vsc" → "Visual Studio Code"). Accents and case are ignored. A recently
//! opened one moves up one step (the last opened the most), then shorter
//! names come first.

use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// The name shown: the file name without .lnk / .url.
    pub label: String,
    pub path: PathBuf,
}

const MAX_DEPTH: usize = 8;
const MAX_ITEMS: usize = 5000;
const HIDDEN: u32 = 0x2;

fn is_shortcut(p: &Path) -> bool {
    let ext = p.extension().map(|x| x.to_string_lossy().to_ascii_lowercase());
    matches!(ext.as_deref(), Some("lnk") | Some("url") | Some("exe") | Some("appref-ms"))
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<Item>) {
    use std::os::windows::fs::MetadataExt;
    let mut entries: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().collect();
    entries.sort_by_key(|e| e.file_name().to_string_lossy().to_lowercase());
    for e in entries {
        if out.len() >= MAX_ITEMS {
            return;
        }
        let p = e.path();
        let Ok(md) = e.metadata() else { continue };
        if md.file_attributes() & HIDDEN != 0 {
            continue;
        }
        if md.is_dir() {
            if depth > 0 {
                walk(&p, depth - 1, out);
            }
        } else if is_shortcut(&p) {
            let label = crate::groups::label(&p);
            // The first one found wins (desktop, then groups, then Start menu).
            if !label.is_empty() && !out.iter().any(|i| i.label.eq_ignore_ascii_case(&label)) {
                out.push(Item { label, path: p });
            }
        }
    }
}

/// Everything the box can open, from `roots` in order: (folder, depth).
/// Depth 0 reads only the folder itself.
pub fn collect(roots: &[(PathBuf, usize)]) -> Vec<Item> {
    let mut out = Vec::new();
    for (dir, depth) in roots {
        walk(dir, (*depth).min(MAX_DEPTH), &mut out);
    }
    out
}

/// Lower case without accents: "Éé Ç" → "ee c".
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(|c| c.to_lowercase())
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'ç' => 'c',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ñ' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ý' | 'ÿ' => 'y',
            c => c,
        })
        .collect()
}

/// How well `label` matches `query` (both folded): higher is better,
/// `None` = no match. An empty query matches everything a little.
pub fn score(query: &str, label: &str) -> Option<u32> {
    let (q, l) = (fold(query.trim()), fold(label));
    if q.is_empty() {
        return Some(1);
    }
    if l.starts_with(&q) {
        return Some(400);
    }
    let word_start = l
        .match_indices(&q)
        .any(|(i, _)| l[..i].chars().last().map(|c| !c.is_alphanumeric()).unwrap_or(true));
    if word_start {
        return Some(300);
    }
    if l.contains(&q) {
        return Some(200);
    }
    // Letters in order, spaces in the query ignored.
    let mut it = l.chars();
    if q.chars().filter(|c| !c.is_whitespace()).all(|qc| it.any(|lc| lc == qc)) {
        return Some(100);
    }
    None
}

/// The best `n` items for `query`. `recent`: paths opened (or added)
/// lately, newest first: they move up about one step. An empty query
/// shows them in that order, then the rest A–Z.
pub fn rank<'a>(items: &'a [Item], query: &str, recent: &[PathBuf], n: usize) -> Vec<&'a Item> {
    if query.trim().is_empty() {
        let mut out: Vec<&Item> = recent.iter().filter_map(|r| items.iter().find(|i| &i.path == r)).collect();
        out.dedup_by(|a, b| a.path == b.path);
        let mut rest: Vec<&Item> = items.iter().filter(|i| !recent.contains(&i.path)).collect();
        rest.sort_by_key(|i| fold(&i.label));
        out.extend(rest);
        out.truncate(n);
        return out;
    }
    let bonus = |p: &Path| recent.iter().position(|r| r == p).map(|i| 150 - 2 * i.min(49) as u32).unwrap_or(0);
    let mut hits: Vec<(u32, &Item)> = items
        .iter()
        .filter_map(|it| score(query, &it.label).map(|s| (s + bonus(&it.path), it)))
        .collect();
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.label.len().cmp(&b.1.label.len())).then(fold(&a.1.label).cmp(&fold(&b.1.label))));
    hits.into_iter().take(n).map(|(_, it)| it).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(label: &str) -> Item {
        Item { label: label.into(), path: PathBuf::from(format!("C:\\x\\{label}.lnk")) }
    }

    #[test]
    fn scores_and_ranks() {
        assert_eq!(score("vis", "Visual Studio Code"), Some(400));
        assert_eq!(score("stu", "Visual Studio Code"), Some(300));
        assert_eq!(score("udi", "Visual Studio Code"), Some(200));
        assert_eq!(score("vsc", "Visual Studio Code"), Some(100));
        assert_eq!(score("eve", "Évènements"), Some(400), "accents ignored");
        assert_eq!(score("zz", "Visual Studio Code"), None);

        let items = vec![item("Notepad++"), item("Microsoft Edge"), item("Edge Dev"), item("Paint")];
        let names = |v: Vec<&Item>| v.iter().map(|i| i.label.clone()).collect::<Vec<_>>();
        assert_eq!(names(rank(&items, "edge", &[], 5)), ["Edge Dev", "Microsoft Edge"]);
        assert_eq!(names(rank(&items, "p", &[], 2)), ["Paint", "Notepad++"]);
        // Recently opened wins among equals and fills the empty box.
        let recent = vec![items[1].path.clone()];
        assert_eq!(names(rank(&items, "edge", &recent, 5)), ["Microsoft Edge", "Edge Dev"]);
        assert_eq!(names(rank(&items, "", &recent, 3)), ["Microsoft Edge", "Edge Dev", "Notepad++"], "empty: recent, then A-Z");
    }

    #[test]
    fn collects_shortcuts_first_one_wins() {
        let base = std::env::temp_dir().join(format!("mdesk-search-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (a, b) = (base.join("Desktop"), base.join("Start"));
        std::fs::create_dir_all(b.join("Tools")).unwrap();
        std::fs::create_dir_all(&a).unwrap();
        std::fs::write(a.join("Paint.lnk"), "").unwrap();
        std::fs::write(a.join("notes.txt"), "").unwrap();
        std::fs::write(b.join("paint.lnk"), "").unwrap(); // same name: the desktop one wins
        std::fs::write(b.join("Tools").join("Calc.lnk"), "").unwrap();
        let items = collect(&[(a.clone(), 0), (b.clone(), 8)]);
        let labels: Vec<_> = items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["Paint", "Calc"]);
        assert_eq!(items[0].path, a.join("Paint.lnk"));
        std::fs::remove_dir_all(&base).unwrap();
    }
}
