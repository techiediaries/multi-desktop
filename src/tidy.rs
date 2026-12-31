//! "Tidy the desktop": moves desktop items into subfolders of the groups
//! folder, by first letter, by month added, or by type. Every run is saved
//! so it can be undone; nothing is ever overwritten.

use crate::groups::label;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const HIDDEN: u32 = 0x2;
const SYSTEM: u32 = 0x4;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct TidyOptions {
    /// "letter", "month" or "type".
    pub mode: String,
    /// Also move files that are not shortcuts.
    pub include_files: bool,
    /// Also move folders.
    pub include_folders: bool,
}

impl Default for TidyOptions {
    fn default() -> Self {
        Self { mode: "letter".into(), include_files: false, include_folders: false }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Move {
    pub from: PathBuf,
    pub to: PathBuf,
}

/// One run, saved so it can be undone.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Record {
    pub time: u64,
    pub moves: Vec<Move>,
    /// Folders the run created (removed again by undo when empty).
    pub created_dirs: Vec<PathBuf>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Summary {
    pub moved: usize,
    /// Folder name → number of items.
    pub buckets: BTreeMap<String, usize>,
    pub errors: Vec<String>,
}

/// The kinds used by the "type" mode; the caller gives their shown names.
pub const KINDS: &[&str] = &["shortcuts", "programs", "documents", "images", "videos", "audio", "archives", "folders", "other"];

pub fn kind(path: &Path, is_dir: bool) -> &'static str {
    if is_dir {
        return "folders";
    }
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "lnk" | "url" | "appref-ms" => "shortcuts",
        "exe" | "bat" | "cmd" | "msi" | "ps1" | "vbs" => "programs",
        "pdf" | "doc" | "docx" | "txt" | "md" | "rtf" | "odt" | "xls" | "xlsx" | "csv" | "ppt" | "pptx" | "json"
        | "html" | "htm" | "xml" | "drawio" | "epub" => "documents",
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "svg" | "ico" | "heic" => "images",
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" => "videos",
        "mp3" | "wav" | "ogg" | "flac" | "m4a" | "aac" => "audio",
        "zip" | "rar" | "7z" | "tar" | "gz" | "iso" | "bkp" => "archives",
        _ => "other",
    }
}

/// "A" for "Antigravity", "E" for "Éditeur", "0-9" for "7zip", "#" otherwise.
/// Letters of other scripts (Arabic…) are their own folder.
pub fn letter(name: &str) -> String {
    let Some(c) = name.chars().find(|c| c.is_alphanumeric()) else { return "#".into() };
    if c.is_ascii_digit() {
        return "0-9".into();
    }
    let base = match c.to_lowercase().next().unwrap_or(c) {
        'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' => 'a',
        'ç' => 'c',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'î' | 'ï' | 'í' | 'ì' => 'i',
        'ô' | 'ö' | 'ó' | 'ò' | 'õ' => 'o',
        'ù' | 'û' | 'ü' | 'ú' => 'u',
        'ÿ' | 'ý' => 'y',
        'ñ' => 'n',
        other => other,
    };
    base.to_uppercase().collect()
}

/// "2026-12" from a time.
pub fn month(t: SystemTime) -> String {
    let days = t.duration_since(UNIX_EPOCH).map(|d| d.as_secs() / 86_400).unwrap_or(0) as i64;
    // Civil date from days since 1970-01-01 (H. Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}")
}

/// `name.ext`, `name (2).ext`, … : the first path not taken on disk or in `taken`.
fn free_path(dir: &Path, file_name: &str, is_dir: bool, taken: &[PathBuf]) -> PathBuf {
    let p = Path::new(file_name);
    let (stem, ext) = if is_dir {
        (file_name.to_string(), String::new())
    } else {
        (
            p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
            p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default(),
        )
    };
    let mut n = 1;
    loop {
        let name = if n == 1 { format!("{stem}{ext}") } else { format!("{stem} ({n}){ext}") };
        let candidate = dir.join(name);
        if !candidate.exists() && !taken.contains(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// What a run would move. `kind_name` gives the folder name of a kind.
/// `keep`: names left where they are (items kept for some desktops: moving
/// them would lose that setting).
pub fn plan(desktop: &Path, root: &Path, opts: &TidyOptions, keep: &[String], kind_name: &dyn Fn(&str) -> String) -> Result<Vec<Move>> {
    if !["letter", "month", "type"].contains(&opts.mode.as_str()) {
        bail!("unknown tidy mode \"{}\"", opts.mode);
    }
    let root_abs = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut moves: Vec<Move> = Vec::new();
    let mut entries: Vec<_> = std::fs::read_dir(desktop)
        .with_context(|| format!("cannot read {}", desktop.display()))?
        .flatten()
        .collect();
    entries.sort_by_key(|e| e.file_name().to_string_lossy().to_lowercase());
    for e in entries {
        let Ok(md) = e.metadata() else { continue };
        if md.file_attributes() & (HIDDEN | SYSTEM) != 0 {
            continue;
        }
        if keep.iter().any(|k| *k == e.file_name().to_string_lossy()) {
            continue;
        }
        let path = e.path();
        // Never the groups folder itself, nor a folder that contains it.
        let abs = path.canonicalize().unwrap_or_else(|_| path.clone());
        if root_abs.starts_with(&abs) {
            continue;
        }
        let is_dir = md.is_dir();
        let k = kind(&path, is_dir);
        let wanted = match k {
            "shortcuts" => true,
            "folders" => opts.include_folders,
            _ => opts.include_files,
        };
        if !wanted {
            continue;
        }
        let bucket = match opts.mode.as_str() {
            "letter" => letter(&label(&path)),
            "month" => month(md.created().or_else(|_| md.modified()).unwrap_or(UNIX_EPOCH)),
            _ => kind_name(k),
        };
        let taken: Vec<PathBuf> = moves.iter().map(|m| m.to.clone()).collect();
        let to = free_path(&root.join(bucket), &e.file_name().to_string_lossy(), is_dir, &taken);
        moves.push(Move { from: path, to });
    }
    Ok(moves)
}

pub fn summarize(root: &Path, moves: &[Move]) -> Summary {
    let mut s = Summary::default();
    for m in moves {
        let bucket = m
            .to
            .strip_prefix(root)
            .ok()
            .and_then(|r| r.components().next())
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .unwrap_or_default();
        *s.buckets.entry(bucket).or_default() += 1;
    }
    s.moved = moves.len();
    s
}

fn move_one(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        // Another drive: copy then delete (files only).
        Err(e) if from.is_file() => {
            std::fs::copy(from, to).map_err(|_| e)?;
            std::fs::remove_file(from)
        }
        Err(e) => Err(e),
    }
}

fn history_dir(data: &Path) -> PathBuf {
    data.join("tidy-history")
}

/// Moves everything in `moves`, saves the record in `data`, and reports.
pub fn apply(root: &Path, moves: &[Move], data: &Path) -> Result<Summary> {
    let mut rec = Record {
        time: SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        ..Default::default()
    };
    let mut errors = Vec::new();
    for m in moves {
        let dir = m.to.parent().unwrap_or(root);
        if !dir.exists() {
            if let Err(e) = std::fs::create_dir_all(dir) {
                errors.push(format!("{}: {e}", dir.display()));
                continue;
            }
            rec.created_dirs.push(dir.to_path_buf());
        }
        match move_one(&m.from, &m.to) {
            Ok(()) => rec.moves.push(m.clone()),
            Err(e) => errors.push(format!("{}: {e}", label(&m.from))),
        }
    }
    if !rec.moves.is_empty() || !rec.created_dirs.is_empty() {
        let dir = history_dir(data);
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join(format!("{}.json", rec.time)), serde_json::to_string_pretty(&rec)?)?;
    }
    let mut s = summarize(root, &rec.moves);
    s.errors = errors;
    Ok(s)
}

/// The newest saved run, if any.
pub fn last(data: &Path) -> Option<(PathBuf, Record)> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(history_dir(data))
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    let f = files.pop()?;
    let rec = serde_json::from_str(&std::fs::read_to_string(&f).ok()?).ok()?;
    Some((f, rec))
}

/// Puts back what the newest run moved, where the old place is still free.
/// Returns (restored, not restored).
pub fn undo_last(data: &Path) -> Result<(usize, Vec<String>)> {
    let Some((file, rec)) = last(data) else { bail!("nothing to undo") };
    let (mut done, mut left) = (0, Vec::new());
    for m in rec.moves.iter().rev() {
        if !m.to.exists() {
            left.push(format!("{}: no longer there", label(&m.to)));
        } else if m.from.exists() {
            left.push(format!("{}: something else has its old place", label(&m.to)));
        } else {
            match move_one(&m.to, &m.from) {
                Ok(()) => done += 1,
                Err(e) => left.push(format!("{}: {e}", label(&m.to))),
            }
        }
    }
    let mut dirs = rec.created_dirs.clone();
    dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    for d in dirs {
        let _ = std::fs::remove_dir(d); // only if empty
    }
    std::fs::remove_file(file)?;
    Ok((done, left))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mdesk-tidy-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn letters_fold_accents_and_group_digits() {
        assert_eq!(letter("antigravity"), "A");
        assert_eq!(letter("Éditeur"), "E");
        assert_eq!(letter("7zip"), "0-9");
        assert_eq!(letter("  (old) notes"), "O");
        assert_eq!(letter("…"), "#");
        assert_eq!(letter("دعاء"), "د");
    }

    #[test]
    fn months_from_unix_time() {
        assert_eq!(month(UNIX_EPOCH), "1970-01");
        // 2026-12-17 12:00 UTC
        assert_eq!(month(UNIX_EPOCH + std::time::Duration::from_secs(1_797_508_800)), "2026-12");
        // 2024-02-29 (leap day)
        assert_eq!(month(UNIX_EPOCH + std::time::Duration::from_secs(1_709_164_800)), "2024-02");
    }

    #[test]
    fn plan_apply_and_undo_round_trip() {
        let base = sandbox("run");
        let desk = base.join("Desktop");
        let root = desk.join("Groups");
        let data = base.join("data");
        std::fs::create_dir_all(desk.join("Projects")).unwrap();
        std::fs::create_dir_all(root.join("B")).unwrap();
        for f in ["Bank.lnk", "bible.url", "Zed.lnk", "notes.txt"] {
            std::fs::write(desk.join(f), f).unwrap();
        }
        std::fs::write(root.join("B").join("Bank.lnk"), "already here").unwrap();

        let names = |k: &str| k.to_string();
        // An item kept for some desktops stays where it is.
        let kept = plan(&desk, &root, &TidyOptions::default(), &["Zed.lnk".to_string()], &names).unwrap();
        assert!(kept.iter().all(|m| !m.from.ends_with("Zed.lnk")) && kept.len() == 2);
        // Shortcuts only: the text file, the folder and Groups stay.
        let moves = plan(&desk, &root, &TidyOptions::default(), &[], &names).unwrap();
        let tos: Vec<_> = moves.iter().map(|m| m.to.strip_prefix(&root).unwrap().to_path_buf()).collect();
        assert_eq!(tos, vec![PathBuf::from(r"B\Bank (2).lnk"), PathBuf::from(r"B\bible.url"), PathBuf::from(r"Z\Zed.lnk")]);

        let s = apply(&root, &moves, &data).unwrap();
        assert_eq!(s.moved, 3);
        assert_eq!(s.buckets.get("B"), Some(&2));
        assert!(s.errors.is_empty());
        assert!(!desk.join("Zed.lnk").exists() && root.join(r"Z\Zed.lnk").exists());
        assert_eq!(std::fs::read_to_string(root.join(r"B\Bank.lnk")).unwrap(), "already here");

        let (restored, left) = undo_last(&data).unwrap();
        assert_eq!((restored, left.len()), (3, 0));
        assert!(desk.join("Zed.lnk").exists() && desk.join("Bank.lnk").exists());
        assert!(!root.join("Z").exists(), "folder made by the run is removed");
        assert!(root.join("B").exists(), "folder that was there before stays");
        assert!(last(&data).is_none());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn type_mode_with_files_and_folders() {
        let base = sandbox("type");
        let desk = base.join("Desktop");
        let root = desk.join("Groups");
        std::fs::create_dir_all(desk.join("Projects")).unwrap();
        for f in ["a.lnk", "b.pdf", "c.png", "d.weird"] {
            std::fs::write(desk.join(f), "").unwrap();
        }
        let opts = TidyOptions { mode: "type".into(), include_files: true, include_folders: true };
        let moves = plan(&desk, &root, &opts, &[], &|k| format!("[{k}]")).unwrap();
        let s = summarize(&root, &moves);
        let got: Vec<_> = s.buckets.keys().cloned().collect();
        assert_eq!(got, vec!["[documents]", "[folders]", "[images]", "[other]", "[shortcuts]"]);
        std::fs::remove_dir_all(&base).unwrap();
    }
}

/// The plan for this PC: desktop → groups folder, with the settings and
/// the folder names of the current language.
pub fn plan_for(cfg: &crate::config::Config, tr: &crate::i18n::I18n) -> Result<(PathBuf, Vec<Move>)> {
    let root = crate::winutil::groups_root(&cfg.groups_folder);
    let keep: Vec<String> = cfg.desktop_items.iter().filter(|(_, ids)| !ids.is_empty()).map(|(n, _)| n.clone()).collect();
    let moves = plan(&crate::winutil::desktop_dir(), &root, &cfg.tidy, &keep, &|k| tr.t(&format!("tidy.kind.{k}"), &[]))?;
    Ok((root, moves))
}
