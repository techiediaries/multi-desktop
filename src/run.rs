//! The "Run" tab of the search box (Win+Alt+Enter, or Tab in the box):
//! type a program or script name, with arguments after it, and run it.
//!
//! What it suggests, in this order when nothing is typed:
//! - commands run before (`run-history.json`, newest first);
//! - your scripts: `%APPDATA%\multi-desktop\scripts` and any extra folders
//!   in `run_folders` (.bat .cmd .ps1 .py .vbs .js .exe .lnk …);
//! - programs on the PATH (notepad, git, code, ping …).
//!
//! Text that matches nothing can still run as typed: Windows finds it the
//! way Win+R does (App Paths, PATH, a full path, a web address).
//! Pure except `collect`, `history` and `record`, which read and write files.

use crate::search::{fold, score};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const HISTORY: &str = "run-history.json";
const KEEP: usize = 50;
const MAX_ITEMS: usize = 6000;
const SCRIPT_EXT: &[&str] = &["bat", "cmd", "ps1", "py", "pyw", "vbs", "js", "exe", "lnk", "url", "ahk", "com"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Run before.
    History,
    /// In a scripts folder.
    Script,
    /// A program on the PATH.
    Program,
    /// Opens the scripts folder.
    Folder,
    /// Nothing matched: run the text as typed.
    Typed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The name to type: the file name without its extension.
    pub label: String,
    pub path: PathBuf,
    pub kind: Kind,
}

/// One row of the Run tab.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// What the row shows and what → puts in the field.
    pub text: String,
    /// The file to run; `None` for `Typed`.
    pub path: Option<PathBuf>,
    pub args: String,
    pub kind: Kind,
}

/// A command run before, kept in the history file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Past {
    pub text: String,
    pub path: Option<PathBuf>,
}

fn ext_of(p: &Path) -> String {
    p.extension().map(|x| x.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

fn stem(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

fn push(out: &mut Vec<Entry>, path: PathBuf, kind: Kind) {
    let label = stem(&path);
    // Skip names like "[" (a Unix tool in Git's folder).
    if label.chars().next().is_some_and(|c| c.is_alphanumeric()) && out.len() < MAX_ITEMS && !out.iter().any(|e| e.label.eq_ignore_ascii_case(&label)) {
        out.push(Entry { label, path, kind });
    }
}

fn scripts_in(dir: &Path, depth: usize, out: &mut Vec<Entry>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().collect();
    entries.sort_by_key(|e| e.file_name().to_string_lossy().to_lowercase());
    for e in entries {
        let p = e.path();
        if p.is_dir() {
            if depth > 0 {
                scripts_in(&p, depth - 1, out);
            }
        } else if SCRIPT_EXT.contains(&ext_of(&p).as_str()) {
            push(out, p, Kind::Script);
        }
    }
}

/// Everything the Run tab can suggest. `scripts`: script folders, the
/// first one being the app's own (it gets an "open the folder" entry named
/// `folder_label`); `path_var` / `pathext`: the PATH and PATHEXT variables.
/// The first name found wins: scripts before programs.
pub fn collect(scripts: &[PathBuf], folder_label: &str, path_var: &str, pathext: &str) -> Vec<Entry> {
    let mut out = Vec::new();
    for dir in scripts {
        scripts_in(dir, 2, &mut out);
    }
    let exts: Vec<String> = pathext
        .split(';')
        .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|e| !e.is_empty())
        .collect();
    for dir in std::env::split_paths(path_var) {
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        files.sort();
        for p in files {
            if exts.contains(&ext_of(&p)) && p.is_file() {
                push(&mut out, p, Kind::Program);
            }
        }
    }
    if let Some(first) = scripts.first() {
        out.push(Entry { label: folder_label.to_string(), path: first.clone(), kind: Kind::Folder });
    }
    out
}

/// Splits a command line into the program and the rest:
/// `"C:\My Tools\x.exe" -v a` → (`C:\My Tools\x.exe`, `-v a`).
pub fn split(line: &str) -> (String, String) {
    let t = line.trim_start();
    if let Some(rest) = t.strip_prefix('"') {
        return match rest.find('"') {
            Some(i) => (rest[..i].to_string(), rest[i + 1..].trim().to_string()),
            None => (rest.to_string(), String::new()),
        };
    }
    match t.find(char::is_whitespace) {
        Some(i) => (t[..i].to_string(), t[i..].trim().to_string()),
        None => (t.to_string(), String::new()),
    }
}

fn join(label: &str, args: &str) -> String {
    let name = if label.contains(' ') { format!("\"{label}\"") } else { label.to_string() };
    if args.is_empty() { name } else { format!("{name} {args}") }
}

/// The best `n` rows for `query`. History matches on the whole line,
/// the other entries on the program name (what is before the first space);
/// the arguments typed are carried over. When nothing is typed: history,
/// then scripts and the folder entry (not the PATH's hundreds of programs). When something is typed and no name is
/// exactly it, the last row runs the text as typed.
pub fn rank(entries: &[Entry], history: &[Past], query: &str, n: usize) -> Vec<Hit> {
    let q = query.trim();
    let (cmd, args) = split(q);
    let mut out: Vec<Hit> = Vec::new();
    let seen = |text: &str, out: &Vec<Hit>| out.iter().any(|h| fold(&h.text) == fold(text));

    if q.is_empty() {
        for p in history.iter().take(n) {
            if !seen(&p.text, &out) {
                let (_, a) = split(&p.text);
                out.push(Hit { text: p.text.clone(), path: p.path.clone(), args: a, kind: Kind::History });
            }
        }
        let mut rest: Vec<&Entry> = entries.iter().filter(|e| e.kind != Kind::Program).collect();
        rest.sort_by_key(|e| (e.kind == Kind::Folder, fold(&e.label)));
        for e in rest {
            if out.len() >= n {
                break;
            }
            if !seen(&e.label, &out) {
                out.push(Hit { text: join(&e.label, ""), path: Some(e.path.clone()), args: String::new(), kind: e.kind });
            }
        }
        return out;
    }

    let mut hits: Vec<(u32, Hit)> = Vec::new();
    for (i, p) in history.iter().enumerate() {
        if let Some(s) = score(q, &p.text) {
            let (_, a) = split(&p.text);
            hits.push((s + 160 - 2 * i.min(50) as u32, Hit { text: p.text.clone(), path: p.path.clone(), args: a, kind: Kind::History }));
        }
    }
    for e in entries {
        if let Some(s) = score(&cmd, &e.label) {
            // Scripts are yours: they come before programs of the same score.
            let own = if e.kind == Kind::Script { 20 } else { 0 };
            let exact = if fold(&e.label) == fold(&cmd) { 200 } else { 0 };
            hits.push((s + own + exact, Hit { text: join(&e.label, &args), path: Some(e.path.clone()), args: args.clone(), kind: e.kind }));
        }
    }
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.text.len().cmp(&b.1.text.len())).then(fold(&a.1.text).cmp(&fold(&b.1.text))));
    for (_, h) in hits {
        if out.len() >= n {
            break;
        }
        if !seen(&h.text, &out) {
            out.push(h);
        }
    }
    let exact = entries.iter().any(|e| fold(&e.label) == fold(&cmd)) || seen(q, &out);
    if !exact {
        out.truncate(n.saturating_sub(1));
        out.push(Hit { text: q.to_string(), path: None, args, kind: Kind::Typed });
    }
    out
}

/// How to start a row: (file, parameters, working folder), for
/// ShellExecute. `keep_open`: in a console window that stays open after
/// the command ends (to read its output).
pub fn plan(hit: &Hit, keep_open: bool) -> (String, String, String) {
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let (file, args) = match &hit.path {
        Some(p) => (p.to_string_lossy().into_owned(), hit.args.clone()),
        None => split(&hit.text),
    };
    let dir = match (&hit.path, hit.kind) {
        (Some(p), Kind::Script) => p.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or(home),
        _ => home,
    };
    let quoted = if file.contains(' ') { format!("\"{file}\"") } else { file.clone() };
    let line = if args.is_empty() { quoted.clone() } else { format!("{quoted} {args}") };
    // A .ps1 opened the normal way goes to Notepad: run it with PowerShell.
    if ext_of(Path::new(&file)) == "ps1" {
        let no_exit = if keep_open { "-NoExit " } else { "" };
        let params = format!("-NoProfile -ExecutionPolicy Bypass {no_exit}-File {line}");
        return ("powershell.exe".into(), params, dir);
    }
    if keep_open {
        return ("cmd.exe".into(), format!("/k \"{line}\""), dir);
    }
    (file, args, dir)
}

/// Commands run before, newest first.
pub fn history(data: &Path) -> Vec<Past> {
    std::fs::read_to_string(data.join(HISTORY))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Puts a command at the top of the history (not "open the folder").
pub fn record(data: &Path, hit: &Hit) {
    if hit.kind == Kind::Folder || hit.text.trim().is_empty() {
        return;
    }
    let mut list = history(data);
    list.retain(|p| fold(&p.text) != fold(&hit.text));
    list.insert(0, Past { text: hit.text.clone(), path: hit.path.clone() });
    list.truncate(KEEP);
    let _ = std::fs::create_dir_all(data);
    let _ = std::fs::write(data.join(HISTORY), serde_json::to_string_pretty(&list).unwrap_or_default());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(label: &str, kind: Kind) -> Entry {
        Entry { label: label.into(), path: PathBuf::from(format!("C:\\x\\{label}.exe")), kind }
    }

    #[test]
    fn splits_command_lines() {
        assert_eq!(split("ping google.com -n 2"), ("ping".into(), "google.com -n 2".into()));
        assert_eq!(split("\"C:\\My Tools\\x.exe\" -v"), ("C:\\My Tools\\x.exe".into(), "-v".into()));
        assert_eq!(split("  notepad  "), ("notepad".into(), "".into()));
    }

    #[test]
    fn ranks_history_scripts_and_typed() {
        let entries = vec![entry("ping", Kind::Program), entry("pip", Kind::Program), entry("backup", Kind::Script), entry("notepad", Kind::Program)];
        let history = vec![Past { text: "ping google.com".into(), path: Some("C:\\x\\ping.exe".into()) }];
        let texts = |v: Vec<Hit>| v.iter().map(|h| h.text.clone()).collect::<Vec<_>>();

        // Empty: history, then scripts (programs only once something is typed).
        assert_eq!(texts(rank(&entries, &history, "", 4)), ["ping google.com", "backup"]);
        // The arguments typed are carried to the program rows.
        let hits = rank(&entries, &history, "pin 8.8.8.8", 5);
        assert_eq!(hits[0].text, "ping 8.8.8.8");
        assert_eq!(hits[0].args, "8.8.8.8");
        assert_eq!(hits.last().unwrap().kind, Kind::Typed, "no exact name: run as typed last");
        // An exact name: no "as typed" row, and it comes first.
        let hits = rank(&entries, &history, "ping", 5);
        assert_eq!(texts(hits.clone())[..2], ["ping", "ping google.com"]);
        assert!(hits.iter().all(|h| h.kind != Kind::Typed));
        // Nothing matches: only the typed row.
        let hits = rank(&entries, &history, "https://example.com", 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(plan(&hits[0], false).0, "https://example.com");
    }

    #[test]
    fn plans_scripts_and_consoles() {
        let ps = Hit { text: "tidy".into(), path: Some("C:\\s\\tidy.ps1".into()), args: "-all".into(), kind: Kind::Script };
        let (f, p, d) = plan(&ps, false);
        assert_eq!(f, "powershell.exe");
        assert_eq!(p, "-NoProfile -ExecutionPolicy Bypass -File C:\\s\\tidy.ps1 -all");
        assert_eq!(d, "C:\\s");
        let ping = Hit { text: "ping x".into(), path: Some("C:\\W\\ping.exe".into()), args: "x".into(), kind: Kind::Program };
        assert_eq!(plan(&ping, false).0, "C:\\W\\ping.exe");
        assert_eq!(plan(&ping, true), ("cmd.exe".into(), "/k \"C:\\W\\ping.exe x\"".into(), std::env::var("USERPROFILE").unwrap_or_default()));
    }

    #[test]
    fn ranks_this_pcs_path_without_panicking() {
        let path = std::env::var("PATH").unwrap_or_default();
        let data = crate::winutil::data_dir();
        let ext = std::env::var("PATHEXT").unwrap_or_default();
        let all = collect(&[data.join("scripts")], "Open my scripts folder", &path, &ext);
        let past = history(&data);
        for q in ["not", "n", "notepad x", "\"C:\\x", "é", "  ", "xyzxyz"] {
            let _ = rank(&all, &past, q, 8);
        }
    }

    #[test]
    fn collects_and_remembers() {
        let base = std::env::temp_dir().join(format!("mdesk-run-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (scripts, bin, data) = (base.join("scripts"), base.join("bin"), base.join("data"));
        std::fs::create_dir_all(scripts.join("sub")).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(scripts.join("backup.ps1"), "").unwrap();
        std::fs::write(scripts.join("sub").join("deploy.bat"), "").unwrap();
        std::fs::write(scripts.join("notes.txt"), "").unwrap();
        std::fs::write(bin.join("tool.exe"), "").unwrap();
        std::fs::write(bin.join("[.exe"), "").unwrap(); // not a name to type
        std::fs::write(bin.join("BACKUP.exe"), "").unwrap(); // same name: the script wins
        let all = collect(&[scripts.clone()], "scripts folder", &bin.to_string_lossy(), ".EXE;.BAT");
        let labels: Vec<_> = all.iter().map(|e| (e.label.as_str(), e.kind)).collect();
        assert_eq!(labels, [("backup", Kind::Script), ("deploy", Kind::Script), ("tool", Kind::Program), ("scripts folder", Kind::Folder)]);

        let hit = Hit { text: "tool -x".into(), path: Some(bin.join("tool.exe")), args: "-x".into(), kind: Kind::Program };
        record(&data, &hit);
        record(&data, &Hit { text: "backup".into(), ..hit.clone() });
        record(&data, &hit);
        let h = history(&data);
        assert_eq!(h.iter().map(|p| p.text.as_str()).collect::<Vec<_>>(), ["tool -x", "backup"]);
        std::fs::remove_dir_all(&base).unwrap();
    }
}
