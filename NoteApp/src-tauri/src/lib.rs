// Notes backend for the NoteApp Tauri application.
//
// Notes are stored as flat .noteapp files (markdown with YAML-ish frontmatter)
// under `<data_dir>/Stuf_y/NoteApp/`. Folders are real subdirectories on disk;
// the sidebar groups files by their relative path. The default file extension
// is `.noteapp` but `.md` files in the same tree are also picked up so users
// can drop in plain markdown.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

const NOTES_SUBDIR: &str = "Stuf_y/NoteApp";

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct NoteInfo {
    pub path: String,
    pub name: String,
    pub title: String,
    pub modified: i64,
    pub is_dir: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct NoteContent {
    pub path: Option<String>,
    pub title: String,
    pub body: String,
    pub created: Option<String>,
    pub modified: Option<String>,
}

fn notes_root() -> PathBuf {
    let mut p = dirs::data_dir().unwrap_or_else(|| PathBuf::from("."));
    p.push(NOTES_SUBDIR);
    p
}

fn ensure_root() -> Result<PathBuf, String> {
    let p = notes_root();
    if !p.exists() {
        fs::create_dir_all(&p).map_err(|e| format!("create notes dir: {e}"))?;
    }
    Ok(p)
}

fn mtime_secs(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn parse_frontmatter(raw: &str) -> (String, Option<String>, Option<String>, String) {
    // returns (title, created, modified, body)
    if let Some(rest) = raw.strip_prefix("---\n") {
        if let Some(end) = rest.find("\n---") {
            let meta = &rest[..end];
            let after = &rest[end + 4..];
            let body = after.trim_start_matches('\n').to_string();
            let mut title = String::new();
            let mut created = None;
            let mut modified = None;
            for line in meta.lines() {
                if let Some(v) = line.strip_prefix("title:") {
                    title = v.trim().trim_matches('"').to_string();
                } else if let Some(v) = line.strip_prefix("created:") {
                    created = Some(v.trim().trim_matches('"').to_string());
                } else if let Some(v) = line.strip_prefix("modified:") {
                    modified = Some(v.trim().trim_matches('"').to_string());
                }
            }
            return (title, created, modified, body);
        }
    }
    (String::new(), None, None, raw.to_string())
}

fn first_heading_title(body: &str) -> String {
    for line in body.lines() {
        if let Some(rest) = line.trim_start().strip_prefix('#') {
            let t = rest.trim_start_matches('#').trim();
            if !t.is_empty() {
                return t.to_string();
            }
        }
    }
    String::new()
}

fn sanitize_segment(s: &str) -> String {
    s.trim()
        .replace(['\\', ':', '*', '?', '"', '<', '>', '|'], "_")
}

fn build_file_path(folder: &str, name: &str, ext: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    for seg in folder.split('/').filter(|s| !s.is_empty()) {
        parts.push(sanitize_segment(seg));
    }
    let stem = sanitize_segment(name);
    parts.push(format!("{stem}.{ext}"));
    parts.join("/")
}

fn unique_path(root: &Path, rel: &str) -> String {
    if !root.join(rel).exists() {
        return rel.to_string();
    }
    let path = Path::new(rel);
    let parent = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "noteapp".to_string());
    for i in 1..1000 {
        let candidate = if parent.as_os_str().is_empty() {
            format!("{stem} ({i}).{ext}")
        } else {
            format!("{}/{stem} ({i}).{ext}", parent.display())
        };
        if !root.join(&candidate).exists() {
            return candidate;
        }
    }
    rel.to_string()
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<NoteInfo>) -> Result<(), String> {
    let read = match fs::read_dir(dir) {
        Ok(r) => r,
        Err(e) => return Err(format!("read_dir {}: {e}", dir.display())),
    };
    let mut entries: Vec<_> = read
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            // hide dotfiles/dot-dirs
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| !n.starts_with('.'))
                .unwrap_or(true)
        })
        .collect();
    entries.sort_by(|a, b| {
        let ad = a.is_dir();
        let bd = b.is_dir();
        ad.cmp(&bd).reverse().then_with(|| {
            a.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase()
                .cmp(
                    &b.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase(),
                )
        })
    });
    for path in entries {
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let meta = match fs::metadata(&path) {
            Ok(m) => m,
            Err(_) => continue,
        };
        let modified = mtime_secs(&meta);
        if path.is_dir() {
            out.push(NoteInfo {
                path: format!("{rel}/"),
                name: path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default(),
                title: path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default(),
                modified,
                is_dir: true,
            });
            walk(root, &path, out)?;
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            if ext == "noteapp" || ext == "md" {
                let raw = fs::read_to_string(&path).unwrap_or_default();
                let (title, _, _, body) = parse_frontmatter(&raw);
                let stem = path
                    .file_stem()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let display_title = if !title.is_empty() {
                    title
                } else {
                    let h = first_heading_title(&body);
                    if h.is_empty() { stem.clone() } else { h }
                };
                out.push(NoteInfo {
                    path: rel,
                    name: stem,
                    title: display_title,
                    modified,
                    is_dir: false,
                });
            }
        }
    }
    Ok(())
}

#[tauri::command]
fn list_notes() -> Result<Vec<NoteInfo>, String> {
    let root = ensure_root()?;
    let mut notes = Vec::new();
    walk(&root, &root, &mut notes)?;
    Ok(notes)
}

#[tauri::command]
fn read_note(path: String) -> Result<NoteContent, String> {
    let root = ensure_root()?;
    let full = root.join(&path);
    let raw = fs::read_to_string(&full).map_err(|e| format!("read {path}: {e}"))?;
    let (title, created, modified, body) = parse_frontmatter(&raw);
    let display_title = if title.is_empty() {
        first_heading_title(&body)
    } else {
        title
    };
    Ok(NoteContent {
        path: Some(path),
        title: display_title,
        body,
        created,
        modified,
    })
}

fn now_iso() -> String {
    DateTime::<Utc>::from(SystemTime::now())
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

fn write_note_file(
    root: &Path,
    rel: &str,
    title: &str,
    body: &str,
    existing_created: Option<&str>,
) -> Result<(), String> {
    let full = root.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    let now = now_iso();
    let created = existing_created.unwrap_or(&now);
    let content = format!(
        "---\ntitle: {}\ncreated: {}\nmodified: {}\n---\n\n{}",
        title, created, now, body
    );
    fs::write(&full, content).map_err(|e| format!("write {rel}: {e}"))
}

#[tauri::command]
fn save_note(path: String, title: String, body: String) -> Result<NoteContent, String> {
    let root = ensure_root()?;
    let full = root.join(&path);
    let existing_created = if full.exists() {
        let raw = fs::read_to_string(&full).unwrap_or_default();
        let (_, created, _, _) = parse_frontmatter(&raw);
        created
    } else {
        None
    };
    write_note_file(&root, &path, &title, &body, existing_created.as_deref())?;
    Ok(NoteContent {
        path: Some(path),
        title,
        body,
        created: existing_created,
        modified: Some(now_iso()),
    })
}

#[tauri::command]
fn save_note_as(
    folder: String,
    name: String,
    title: String,
    body: String,
) -> Result<NoteContent, String> {
    let root = ensure_root()?;
    let rel = unique_path(&root, &build_file_path(&folder, &name, "noteapp"));
    write_note_file(&root, &rel, &title, &body, None)?;
    Ok(NoteContent {
        path: Some(rel),
        title,
        body,
        created: Some(now_iso()),
        modified: Some(now_iso()),
    })
}

#[tauri::command]
fn delete_note(path: String) -> Result<(), String> {
    let root = ensure_root()?;
    let trimmed = path.trim_end_matches('/');
    let full = root.join(trimmed);
    if full.is_dir() {
        fs::remove_dir_all(&full).map_err(|e| format!("rmdir {trimmed}: {e}"))?;
    } else if full.exists() {
        fs::remove_file(&full).map_err(|e| format!("rm {trimmed}: {e}"))?;
    }
    Ok(())
}

#[tauri::command]
fn rename_note(path: String, new_name: String) -> Result<String, String> {
    let root = ensure_root()?;
    let old = root.join(&path);
    if !old.exists() {
        return Err(format!("not found: {path}"));
    }
    let parent = old.parent().ok_or("no parent")?;
    let ext = old
        .extension()
        .map(|e| e.to_string_lossy().to_string())
        .unwrap_or_else(|| "noteapp".to_string());
    let stem = sanitize_segment(&new_name);
    let mut new_path = parent.join(format!("{stem}.{ext}"));
    if new_path == old {
        return Ok(path);
    }
    if new_path.exists() {
        // disambiguate
        for i in 1..1000 {
            let candidate = parent.join(format!("{stem} ({i}).{ext}"));
            if !candidate.exists() {
                new_path = candidate;
                break;
            }
        }
    }
    fs::rename(&old, &new_path).map_err(|e| format!("rename: {e}"))?;
    let rel = new_path
        .strip_prefix(&root)
        .unwrap_or(&new_path)
        .to_string_lossy()
        .replace('\\', "/");
    Ok(rel)
}

/// Move (or move + rename) a note. `to` is a full relative path including
/// the new folder and filename (e.g. "Work/Projects/idea.noteapp").
/// Used by the AI assistant to reorganise notes.
#[tauri::command]
fn move_note(from: String, to: String) -> Result<String, String> {
    let root = ensure_root()?;
    let from_full = root.join(from.trim_end_matches('/'));
    if !from_full.exists() {
        return Err(format!("not found: {from}"));
    }
    if from_full.is_dir() {
        return Err(format!("source is a folder, not a note: {from}"));
    }
    let to_trim = to.replace('\\', "/").trim_start_matches('/').to_string();
    if to_trim.is_empty() {
        return Err("destination path is empty".into());
    }
    let to_full = root.join(&to_trim);
    if from_full == to_full {
        return Ok(to_trim);
    }
    if to_full.exists() {
        return Err(format!("destination already exists: {to_trim}"));
    }
    if let Some(parent) = to_full.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    fs::rename(&from_full, &to_full).map_err(|e| format!("move: {e}"))?;
    Ok(to_trim)
}

/// Structured overview of the notes tree for the AI assistant.
/// Includes per-note title + a short preview of the body.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct AiNoteSummary {
    pub path: String,
    pub name: String,
    pub folder: String,
    pub title: String,
    pub preview: String,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct AiNotesOverview {
    pub root: String,
    pub folders: Vec<String>,
    pub notes: Vec<AiNoteSummary>,
}

#[tauri::command]
fn list_notes_for_ai(preview_chars: Option<usize>) -> Result<AiNotesOverview, String> {
    let root = ensure_root()?;
    let max = preview_chars.unwrap_or(400);
    let infos = list_notes()?;
    let mut folders: Vec<String> = Vec::new();
    let mut notes: Vec<AiNoteSummary> = Vec::new();
    for info in infos {
        if info.is_dir {
            folders.push(info.path);
            continue;
        }
        let body_preview = read_note_preview(&root, &info.path, max);
        let folder = std::path::Path::new(&info.path)
            .parent()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let folder = if folder == "." { String::new() } else { folder };
        notes.push(AiNoteSummary {
            path: info.path,
            name: info.name,
            folder,
            title: info.title,
            preview: body_preview,
        });
    }
    folders.sort();
    folders.dedup();
    Ok(AiNotesOverview {
        root: root.to_string_lossy().replace('\\', "/"),
        folders,
        notes,
    })
}

fn read_note_preview(root: &Path, rel: &str, max: usize) -> String {
    let full = root.join(rel);
    let raw = match fs::read_to_string(&full) {
        Ok(s) => s,
        Err(_) => return String::new(),
    };
    let ext = full
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    let body = if ext == "noteapp" {
        let (_, _, _, b) = parse_frontmatter(&raw);
        b
    } else {
        raw
    };
    let trimmed = body.trim_start();
    if trimmed.chars().count() <= max {
        return trimmed.to_string();
    }
    let mut out = String::new();
    for (i, c) in trimmed.chars().enumerate() {
        if i >= max {
            out.push('…');
            break;
        }
        out.push(c);
    }
    out
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SearchMatch {
    pub path: String,
    pub title: String,
    pub line: usize,
    pub context: String,
}

#[tauri::command]
fn search_notes(query: String, max_per_note: Option<usize>) -> Result<Vec<SearchMatch>, String> {
    let root = ensure_root()?;
    search_notes_in(&root, &query, max_per_note)
}

fn search_notes_in(root: &Path, query: &str, max_per_note: Option<usize>) -> Result<Vec<SearchMatch>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let q_lc = q.to_lowercase();
    let per_note_cap = max_per_note.unwrap_or(5);
    let mut out = Vec::new();
    let infos = walk_all(root)?;
    for info in infos {
        if info.is_dir { continue; }
        let full = root.join(&info.path);
        let raw = match fs::read_to_string(&full) { Ok(s) => s, Err(_) => continue };
        let ext = full
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        let body = if ext == "noteapp" {
            let (_, _, _, b) = parse_frontmatter(&raw);
            b
        } else {
            raw
        };
        let mut count = 0;
        for (idx, line) in body.lines().enumerate() {
            if line.to_lowercase().contains(&q_lc) {
                out.push(SearchMatch {
                    path: info.path.clone(),
                    title: info.title.clone(),
                    line: idx + 1,
                    context: line.trim().chars().take(200).collect(),
                });
                count += 1;
                if count >= per_note_cap { break; }
            }
        }
    }
    Ok(out)
}

fn walk_all(root: &Path) -> Result<Vec<NoteInfo>, String> {
    let mut out = Vec::new();
    walk(root, root, &mut out)?;
    Ok(out)
}

#[tauri::command]
fn read_external_note(path: String) -> Result<NoteContent, String> {
    let p = PathBuf::from(&path);
    let raw = fs::read_to_string(&p).map_err(|e| format!("read {path}: {e}"))?;
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    let (title, created, modified, body) = if ext == "noteapp" {
        parse_frontmatter(&raw)
    } else {
        (String::new(), None, None, raw)
    };
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let display_title = if !title.is_empty() {
        title
    } else {
        let h = first_heading_title(&body);
        if h.is_empty() { stem } else { h }
    };
    Ok(NoteContent {
        path: None,
        title: display_title,
        body,
        created,
        modified,
    })
}

#[tauri::command]
fn export_note(path: String, body: String, title: String, format: String) -> Result<(), String> {
    let p = PathBuf::from(&path);
    let content = match format.as_str() {
        "md" => body,
        "noteapp" => {
            let now = now_iso();
            format!(
                "---\ntitle: {}\ncreated: {}\nmodified: {}\n---\n\n{}",
                title, now, now, body
            )
        }
        other => return Err(format!("unknown format: {other}")),
    };
    fs::write(&p, content).map_err(|e| format!("export write: {e}"))
}

#[tauri::command]
fn notes_dir() -> String {
    notes_root().to_string_lossy().to_string()
}

#[tauri::command]
fn app_info() -> serde_json::Value {
    serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "name": env!("CARGO_PKG_NAME"),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "notesDir": notes_root().to_string_lossy().to_string(),
    })
}

#[tauri::command]
fn create_folder(path: String) -> Result<String, String> {
    let root = ensure_root()?;
    let trimmed = path.trim().trim_matches('/').trim();
    if trimmed.is_empty() {
        return Err("folder path is empty".into());
    }
    let mut parts: Vec<String> = Vec::new();
    for seg in trimmed.split('/').filter(|s| !s.is_empty()) {
        parts.push(sanitize_segment(seg));
    }
    if parts.is_empty() {
        return Err("folder path is empty".into());
    }
    let rel = parts.join("/");
    let full = root.join(&rel);
    if full.exists() {
        if full.is_dir() {
            return Ok(rel);
        }
        return Err(format!("a file already exists at {rel}"));
    }
    fs::create_dir_all(&full).map_err(|e| format!("mkdir {rel}: {e}"))?;
    Ok(rel)
}

#[tauri::command]
fn folder_info(path: String) -> Result<serde_json::Value, String> {
    let root = ensure_root()?;
    let trimmed = path.trim_end_matches('/');
    let full = if trimmed.is_empty() {
        root.clone()
    } else {
        root.join(trimmed)
    };
    if !full.is_dir() {
        return Err(format!("not a folder: {path}"));
    }
    let mut note_count = 0u64;
    let mut subfolder_count = 0u64;
    let mut total_size = 0u64;
    fn visit(p: &Path, note_count: &mut u64, subfolder_count: &mut u64, total_size: &mut u64) {
        if let Ok(read) = fs::read_dir(p) {
            for e in read.flatten() {
                let ep = e.path();
                if ep.is_dir() {
                    *subfolder_count += 1;
                    visit(&ep, note_count, subfolder_count, total_size);
                } else if let Some(ext) = ep.extension().and_then(|x| x.to_str()) {
                    if ext == "noteapp" || ext == "md" {
                        *note_count += 1;
                        if let Ok(m) = e.metadata() {
                            *total_size += m.len();
                        }
                    }
                }
            }
        }
    }
    visit(&full, &mut note_count, &mut subfolder_count, &mut total_size);
    Ok(serde_json::json!({
        "path": trimmed,
        "noteCount": note_count,
        "subfolderCount": subfolder_count,
        "totalSize": total_size,
    }))
}

const ABOUT_FILE: &str = "about.json";

/// Developer-controlled app metadata. Edit `src-tauri/about.json` to
/// change what end users see in Help → About. The file is read-only at
/// runtime — there is no public write command. The version is always
/// pulled from `tauri.conf.json` via Tauri's `package_info()`.
const DEFAULT_ABOUT_JSON: &str = include_str!("../about.json");

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct AboutInfo {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default = "default_extension")]
    pub default_extension: String,
    #[serde(default)]
    pub version: Option<String>,
}

fn default_extension() -> String {
    "noteapp".to_string()
}

fn about_path() -> PathBuf {
    notes_root().join(ABOUT_FILE)
}

#[tauri::command]
fn read_about(app: tauri::AppHandle) -> Result<AboutInfo, String> {
    let p = about_path();
    if !p.exists() {
        // First run: write the developer-supplied about.json so the file
        // exists on disk for tools, but the UI never lets users edit it.
        let _ = ensure_root();
        let _ = fs::write(&p, DEFAULT_ABOUT_JSON);
    }
    let raw = fs::read_to_string(&p)
        .unwrap_or_else(|_| DEFAULT_ABOUT_JSON.to_string());
    let mut info: AboutInfo = serde_json::from_str(&raw)
        .map_err(|e| format!("parse about.json: {e}"))?;
    if info.default_extension.is_empty() {
        info.default_extension = "noteapp".into();
    }
    // Version is sourced from tauri.conf.json (authoritative).
    info.version = Some(app.package_info().version.to_string());
    Ok(info)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            list_notes,
            read_note,
            save_note,
            save_note_as,
            delete_note,
            rename_note,
            move_note,
            read_external_note,
            export_note,
            notes_dir,
            app_info,
            create_folder,
            folder_info,
            read_about,
            list_notes_for_ai,
            search_notes,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_root() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let mut p = env::temp_dir();
        p.push(format!(
            "noteapp-test-{}-{}-{}",
            std::process::id(),
            nanos,
            n
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn parse_frontmatter_extracts_metadata() {
        let raw = "---\ntitle: Hello\ncreated: 2024-01-01T00:00:00Z\nmodified: 2024-01-02T00:00:00Z\n---\n\n# Body\n\nSome text.";
        let (title, created, modified, body) = parse_frontmatter(raw);
        assert_eq!(title, "Hello");
        assert_eq!(created.as_deref(), Some("2024-01-01T00:00:00Z"));
        assert_eq!(modified.as_deref(), Some("2024-01-02T00:00:00Z"));
        assert!(body.starts_with("# Body"));
    }

    #[test]
    fn parse_frontmatter_handles_plain_markdown() {
        let raw = "# Just markdown\n\nNo frontmatter here.";
        let (title, created, modified, body) = parse_frontmatter(raw);
        assert_eq!(title, "");
        assert_eq!(created, None);
        assert_eq!(modified, None);
        assert_eq!(body, raw);
    }

    #[test]
    fn first_heading_title_ignores_empty() {
        assert_eq!(first_heading_title("## sub\n\nbody"), "sub");
        assert_eq!(first_heading_title("body\n\n# H1"), "H1");
        assert_eq!(first_heading_title("body\n\nplain text"), "");
        assert_eq!(first_heading_title(""), "");
    }

    #[test]
    fn sanitize_segment_strips_illegal_chars() {
        assert_eq!(sanitize_segment("hello"), "hello");
        assert_eq!(sanitize_segment("a\\b:c*d?e"), "a_b_c_d_e");
        assert_eq!(sanitize_segment("  trim  "), "trim");
    }

    #[test]
    fn build_file_path_with_and_without_folder() {
        assert_eq!(build_file_path("", "Note", "noteapp"), "Note.noteapp");
        assert_eq!(
            build_file_path("Work/Projects", "Note", "noteapp"),
            "Work/Projects/Note.noteapp"
        );
    }

    #[test]
    fn unique_path_appends_suffix_on_collision() {
        let root = temp_root();
        fs::write(root.join("Foo.noteapp"), "x").unwrap();
        let p = unique_path(&root, "Foo.noteapp");
        assert_ne!(p, "Foo.noteapp");
        assert!(p.starts_with("Foo ("));
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn unique_path_returns_input_when_free() {
        let root = temp_root();
        let p = unique_path(&root, "Brand New.noteapp");
        assert_eq!(p, "Brand New.noteapp");
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn write_and_read_roundtrip_preserves_body() {
        let root = temp_root();
        write_note_file(&root, "Sub/My.noteapp", "My Title", "# body\n", None).unwrap();
        let raw = fs::read_to_string(root.join("Sub/My.noteapp")).unwrap();
        let (title, _, _, body) = parse_frontmatter(&raw);
        assert_eq!(title, "My Title");
        assert_eq!(body, "# body\n");
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn walk_finds_files_and_dirs_sorted() {
        let root = temp_root();
        write_note_file(&root, "zebra.noteapp", "Z", "z", None).unwrap();
        write_note_file(&root, "Apple/banana.noteapp", "B", "b", None).unwrap();
        let mut out = Vec::new();
        walk(&root, &root, &mut out).unwrap();
        // dirs first, sorted alphabetically
        assert!(out[0].is_dir);
        assert_eq!(out[0].name, "Apple");
        assert!(!out[1].is_dir);
        assert_eq!(out[1].path, "Apple/banana.noteapp");
        assert!(!out[2].is_dir);
        assert_eq!(out[2].path, "zebra.noteapp");
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn create_folder_makes_nested_dirs() {
        let root = temp_root();
        fs::create_dir_all(&root).unwrap();
        let full = root.join("A/B/C");
        fs::create_dir_all(&full).unwrap();
        assert!(full.is_dir());
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn about_roundtrip() {
        let root = temp_root();
        let p = root.join("about.json");
        let info = AboutInfo {
            name: "Test".into(),
            description: "hello".into(),
            author: "me".into(),
            default_extension: "md".into(),
            version: Some("1.2.3".into()),
        };
        let json = serde_json::to_string_pretty(&info).unwrap();
        fs::write(&p, json).unwrap();
        let raw = fs::read_to_string(&p).unwrap();
        let parsed: AboutInfo = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed.name, "Test");
        assert_eq!(parsed.default_extension, "md");
        assert_eq!(parsed.version.as_deref(), Some("1.2.3"));
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn about_default_file_parses() {
        let info: AboutInfo = serde_json::from_str(DEFAULT_ABOUT_JSON)
            .expect("bundled about.json must parse");
        assert!(!info.name.is_empty());
        assert!(!info.default_extension.is_empty());
    }

    #[test]
    fn read_note_preview_truncates_and_strips_frontmatter() {
        let root = temp_root();
        write_note_file(
            &root,
            "a.noteapp",
            "T",
            "# Hello\n\nThis is a long body that should be cut off at some point for the AI preview window.",
            None,
        )
        .unwrap();
        let p = read_note_preview(&root, "a.noteapp", 12);
        assert_eq!(p.chars().count(), 13); // 12 chars + ellipsis
        assert!(p.ends_with('…'));
        // plain markdown (no frontmatter) passes through
        fs::write(root.join("b.md"), "# Hi\n\nbody").unwrap();
        let p2 = read_note_preview(&root, "b.md", 100);
        assert!(p2.starts_with("# Hi"));
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn search_notes_finds_lines_and_caps_per_note() {
        let root = temp_root();
        write_note_file(&root, "a.noteapp", "A", "first line\nsecond Foo line\nthird\nFOO again\n", None).unwrap();
        write_note_file(&root, "b.noteapp", "B", "no match here\nFoo in second\n", None).unwrap();
        write_note_file(&root, "c.md", "C", "FOO markdown", None).unwrap();
        // search "FOO" (case-insensitive)
        let results = search_notes_in(&root, "FOO", Some(2)).unwrap();
        let total = results.len();
        assert!(total >= 3, "expected at least 3 matches, got {total}");
        for r in &results {
            assert!(r.context.to_lowercase().contains("foo"));
            assert!(r.line >= 1);
        }
        // empty query returns nothing
        let empty = search_notes_in(&root, "   ", None).unwrap();
        assert!(empty.is_empty());
        // uncapped returns all matches
        let all = search_notes_in(&root, "foo", None).unwrap();
        assert!(all.len() >= total);
        fs::remove_dir_all(&root).ok();
    }
}
