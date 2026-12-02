use crate::config::{SortBy, SortConfig};
use chrono::{DateTime, Local};
use std::cmp::Ordering;
use std::ffi::CString;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering as AtomicOrdering};
use std::sync::Arc;
use std::time::SystemTime;

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub is_exec: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub perms_str: String,
    pub ext: String,
}

impl Entry {
    pub fn icon(&self, nerd: bool) -> &'static str {
        if !nerd {
            return if self.is_dir {
                "[D]"
            } else if self.is_symlink {
                "[L]"
            } else if self.is_exec {
                "[*]"
            } else {
                "   "
            };
        }
        if self.is_symlink {
            return " ";
        }
        if self.is_dir {
            return match self.name.as_str() {
                ".git" => " ",
                "src" => "󰴉 ",
                "Downloads" => "󰉍 ",
                "Documents" => "󰈙 ",
                "Pictures" => "󰉏 ",
                "Music" => "󱍙 ",
                "Videos" => "󰕧 ",
                _ => " ",
            };
        }
        match self.ext.as_str() {
            "rs" => " ",
            "py" => " ",
            "js" | "mjs" => " ",
            "ts" | "tsx" => " ",
            "json" | "jsonc" => " ",
            "toml" | "yaml" | "yml" | "ini" | "conf" => " ",
            "md" | "txt" => " ",
            "sh" | "bash" | "zsh" | "fish" => " ",
            "html" | "css" => " ",
            "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" => " ",
            "mp3" | "flac" | "wav" | "ogg" | "m4a" => "󰎆 ",
            "mp4" | "mkv" | "webm" => " ",
            "zip" | "tar" | "gz" | "xz" | "zst" | "7z" | "bz2" => " ",
            "pdf" => " ",
            "lock" => " ",
            _ if self.is_exec => " ",
            _ => " ",
        }
    }

    pub fn formatted_size(&self) -> String {
        if self.is_dir {
            return "   DIR".to_string();
        }
        format_bytes(self.size)
    }

    pub fn formatted_time(&self) -> String {
        match self.modified {
            Some(st) => {
                let dt: DateTime<Local> = st.into();
                dt.format("%Y-%m-%d %H:%M").to_string()
            }
            None => "---- -- -- --:--".to_string(),
        }
    }
}

pub fn format_bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "K", "M", "G", "T"];
    if n < 1024 {
        return format!("{n:>4} B");
    }
    let mut val = n as f64;
    let mut idx = 0;
    while val >= 1024.0 && idx < UNITS.len() - 1 {
        val /= 1024.0;
        idx += 1;
    }
    format!("{val:>4.1}{}", UNITS[idx])
}

pub fn format_perms(mode: u32, is_dir: bool, is_symlink: bool) -> String {
    let kind = if is_symlink {
        'l'
    } else if is_dir {
        'd'
    } else {
        '-'
    };
    let bits = [
        (0o400, 'r'), (0o200, 'w'), (0o100, 'x'),
        (0o040, 'r'), (0o020, 'w'), (0o010, 'x'),
        (0o004, 'r'), (0o002, 'w'), (0o001, 'x'),
    ];
    let mut out = String::with_capacity(10);
    out.push(kind);
    for (mask, ch) in bits {
        out.push(if mode & mask != 0 { ch } else { '-' });
    }
    out
}

pub fn read_dir_sorted(path: &Path, show_hidden: bool, sort: &SortConfig) -> Result<Vec<Entry>, String> {
    let rd = fs::read_dir(path).map_err(|e| match e.kind() {
        ErrorKind::PermissionDenied => format!("Permission denied (EACCES): {}", path.display()),
        ErrorKind::NotFound => format!("Not found: {}", path.display()),
        _ => format!("{}: {e}", path.display()),
    })?;

    let mut entries = Vec::new();
    for item in rd {
        let Ok(de) = item else { continue };
        let name = de.file_name().to_string_lossy().into_owned();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        let p = de.path();
        let sym_meta = fs::symlink_metadata(&p);
        let target_meta = fs::metadata(&p);
        let is_symlink = sym_meta.as_ref().map(|m| m.file_type().is_symlink()).unwrap_or(false);
        let meta = target_meta.as_ref().or(sym_meta.as_ref()).ok();

        let is_dir = meta.map(|m| m.is_dir()).unwrap_or(false);
        let size = meta.map(|m| m.len()).unwrap_or(0);
        let modified = meta.and_then(|m| m.modified().ok());
        let mode = meta.map(|m| m.permissions().mode()).unwrap_or(0);
        let is_exec = !is_dir && (mode & 0o111 != 0);
        let ext = p
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();

        entries.push(Entry {
            name,
            path: p,
            is_dir,
            is_symlink,
            is_exec,
            size,
            modified,
            perms_str: format_perms(mode, is_dir, is_symlink),
            ext,
        });
    }

    sort_entries(&mut entries, sort);
    Ok(entries)
}

pub fn sort_entries(entries: &mut [Entry], sort: &SortConfig) {
    entries.sort_by(|a, b| {
        if sort.dirs_first && a.is_dir != b.is_dir {
            return if a.is_dir { Ordering::Less } else { Ordering::Greater };
        }
        let ord = match sort.by {
            SortBy::Name => cmp_name(&a.name, &b.name, sort.case_sensitive),
            SortBy::Size => a.size.cmp(&b.size).then_with(|| cmp_name(&a.name, &b.name, sort.case_sensitive)),
            SortBy::Modified => a.modified.cmp(&b.modified).then_with(|| cmp_name(&a.name, &b.name, sort.case_sensitive)),
            SortBy::Extension => a.ext.cmp(&b.ext).then_with(|| cmp_name(&a.name, &b.name, sort.case_sensitive)),
        };
        if sort.reverse { ord.reverse() } else { ord }
    });
}

fn cmp_name(a: &str, b: &str, case_sensitive: bool) -> Ordering {
    if case_sensitive {
        a.cmp(b)
    } else {
        a.to_lowercase().cmp(&b.to_lowercase())
    }
}

pub fn disk_usage(path: &Path) -> Option<(u64, u64)> {
    let cstr = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut vfs: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(cstr.as_ptr(), &mut vfs) };
    if rc != 0 {
        return None;
    }
    let frsize = vfs.f_frsize as u64;
    let total = (vfs.f_blocks as u64).saturating_mul(frsize);
    let avail = (vfs.f_bavail as u64).saturating_mul(frsize);
    let used = total.saturating_sub(avail);
    Some((used, total))
}

pub fn git_status(path: &Path) -> Option<(String, bool)> {
    let branch_out = Command::new("git")
        .args(["-C", &path.to_string_lossy(), "rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .ok()?;
    if !branch_out.status.success() {
        return None;
    }
    let branch = String::from_utf8_lossy(&branch_out.stdout).trim().to_string();
    let status_out = Command::new("git")
        .args(["-C", &path.to_string_lossy(), "status", "--porcelain"])
        .output()
        .ok()?;
    let dirty = !status_out.stdout.is_empty();
    Some((branch, dirty))
}

pub fn unique_dest(dest: PathBuf) -> PathBuf {
    if !dest.exists() {
        return dest;
    }
    let parent = dest.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    let stem = dest.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = dest.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    for i in 1..1000 {
        let cand = parent.join(format!("{stem}_copy{i}{ext}"));
        if !cand.exists() {
            return cand;
        }
    }
    dest
}

pub fn copy_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    if src.is_dir() {
        fs::create_dir_all(dst).map_err(|e| e.to_string())?;
        for item in fs::read_dir(src).map_err(|e| e.to_string())? {
            let de = item.map_err(|e| e.to_string())?;
            copy_recursive(&de.path(), &dst.join(de.file_name()))?;
        }
        Ok(())
    } else {
        fs::copy(src, dst).map(|_| ()).map_err(|e| e.to_string())
    }
}

pub fn move_exact(src: &Path, dst: &Path) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if fs::rename(src, dst).is_err() {
        copy_recursive(src, dst)?;
        if src.is_dir() {
            fs::remove_dir_all(src).map_err(|e| e.to_string())?;
        } else {
            fs::remove_file(src).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

pub fn copy_paths(sources: &[PathBuf], dest_dir: &Path) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let mut pairs = Vec::new();
    for src in sources {
        let Some(name) = src.file_name() else { continue };
        let dst = unique_dest(dest_dir.join(name));
        copy_recursive(src, &dst)?;
        pairs.push((src.clone(), dst));
    }
    Ok(pairs)
}

pub fn move_paths(sources: &[PathBuf], dest_dir: &Path) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let mut pairs = Vec::new();
    for src in sources {
        let Some(name) = src.file_name() else { continue };
        let dst = unique_dest(dest_dir.join(name));
        move_exact(src, &dst)?;
        pairs.push((src.clone(), dst));
    }
    Ok(pairs)
}

pub fn trash_paths(paths: &[PathBuf]) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).ok_or("HOME unset")?;
    let files_dir = home.join(".local/share/Trash/files");
    let info_dir = home.join(".local/share/Trash/info");
    fs::create_dir_all(&files_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&info_dir).map_err(|e| e.to_string())?;
    let now = Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
    let mut pairs = Vec::new();
    for p in paths {
        let Some(name) = p.file_name() else { continue };
        let dst = unique_dest(files_dir.join(name));
        let trash_name = dst.file_name().unwrap().to_string_lossy();
        let info_path = info_dir.join(format!("{trash_name}.trashinfo"));
        let info_body = format!("[Trash Info]\nPath={}\nDeletionDate={now}\n", p.display());
        fs::write(&info_path, info_body).map_err(|e| e.to_string())?;
        move_exact(p, &dst)?;
        pairs.push((p.clone(), dst));
    }
    Ok(pairs)
}

#[derive(Debug, Clone)]
pub struct TrashItem {
    pub name: String,
    pub trashed_path: PathBuf,
    pub orig_path: PathBuf,
    pub deleted_at: String,
    pub size: u64,
    pub is_dir: bool,
}

pub fn list_trash() -> Vec<TrashItem> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Vec::new();
    };
    let files_dir = home.join(".local/share/Trash/files");
    let info_dir = home.join(".local/share/Trash/info");
    let Ok(rd) = fs::read_dir(&files_dir) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for ent in rd.flatten() {
        let trashed_path = ent.path();
        let name = ent.file_name().to_string_lossy().into_owned();
        let info_path = info_dir.join(format!("{name}.trashinfo"));
        let mut orig_path = home.join(&name);
        let mut deleted_at = String::new();
        if let Ok(info) = fs::read_to_string(&info_path) {
            for line in info.lines() {
                if let Some(p) = line.strip_prefix("Path=") {
                    orig_path = PathBuf::from(p);
                } else if let Some(d) = line.strip_prefix("DeletionDate=") {
                    deleted_at = d.replace('T', " ");
                }
            }
        }
        let meta = fs::symlink_metadata(&trashed_path).ok();
        let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
        let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        items.push(TrashItem {
            name,
            trashed_path,
            orig_path,
            deleted_at,
            size,
            is_dir,
        });
    }
    items.sort_by(|a, b| b.deleted_at.cmp(&a.deleted_at).then_with(|| a.name.cmp(&b.name)));
    items
}

pub fn delete_from_trash(trashed: &Path) -> Result<(), String> {
    if trashed.is_dir() {
        fs::remove_dir_all(trashed).map_err(|e| e.to_string())?;
    } else if trashed.exists() || fs::symlink_metadata(trashed).is_ok() {
        fs::remove_file(trashed).map_err(|e| e.to_string())?;
    }
    if let (Some(home), Some(name)) = (std::env::var_os("HOME").map(PathBuf::from), trashed.file_name()) {
        let info_path = home
            .join(".local/share/Trash/info")
            .join(format!("{}.trashinfo", name.to_string_lossy()));
        let _ = fs::remove_file(info_path);
    }
    Ok(())
}

pub fn restore_from_trash(orig: &Path, trashed: &Path) -> Result<(), String> {
    let target = if orig.exists() {
        unique_dest(orig.to_path_buf())
    } else {
        orig.to_path_buf()
    };
    move_exact(trashed, &target)?;
    if let (Some(home), Some(name)) = (std::env::var_os("HOME").map(PathBuf::from), trashed.file_name()) {
        let info_path = home
            .join(".local/share/Trash/info")
            .join(format!("{}.trashinfo", name.to_string_lossy()));
        let _ = fs::remove_file(info_path);
    }
    Ok(())
}

pub fn empty_trash() -> Result<String, String> {
    if Command::new("trash-empty").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok() {
        let st = Command::new("trash-empty").status().map_err(|e| e.to_string())?;
        return if st.success() {
            Ok("Trash emptied".to_string())
        } else {
            Err("trash-empty failed".to_string())
        };
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).ok_or("HOME unset")?;
    for sub in ["files", "info"] {
        let d = home.join(".local/share/Trash").join(sub);
        if d.exists() {
            fs::remove_dir_all(&d).map_err(|e| e.to_string())?;
            fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        }
    }
    Ok("Trash emptied".to_string())
}

pub fn create_dir_safe(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(|e| e.to_string())
}

pub fn delete_permanent(paths: &[PathBuf]) -> Result<usize, String> {
    let mut count = 0;
    for p in paths {
        if p.is_dir() {
            fs::remove_dir_all(p).map_err(|e| e.to_string())?;
        } else {
            fs::remove_file(p).map_err(|e| e.to_string())?;
        }
        count += 1;
    }
    Ok(count)
}

pub fn toggle_executable(path: &Path) -> Result<bool, String> {
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    let mut perms = meta.permissions();
    let mode = perms.mode();
    let make_exec = mode & 0o111 == 0;
    let new_mode = if make_exec { mode | 0o755 } else { mode & !0o111 };
    perms.set_mode(new_mode);
    fs::set_permissions(path, perms).map_err(|e| e.to_string())?;
    Ok(make_exec)
}

pub fn extract_archive(path: &Path, dest_dir: &Path) -> Result<String, String> {
    let name = path.file_name().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    let out = if name.ends_with(".tar.zst") || name.ends_with(".tzst") {
        Command::new("tar").args(["--zstd", "-xf"]).arg(path).arg("-C").arg(dest_dir).output()
    } else if name.ends_with(".tar.gz") || name.ends_with(".tgz") || name.ends_with(".tar.xz") || name.ends_with(".tar.bz2") || name.ends_with(".tar") {
        Command::new("tar").arg("-xf").arg(path).arg("-C").arg(dest_dir).output()
    } else if name.ends_with(".zip") {
        Command::new("unzip").arg("-o").arg(path).arg("-d").arg(dest_dir).output()
    } else if name.ends_with(".7z") {
        Command::new("7z").arg("x").arg("-y").arg(format!("-o{}", dest_dir.display())).arg(path).output()
    } else {
        return Err("Unsupported archive format".to_string());
    };
    let out = out.map_err(|e| format!("Extractor failed: {e}"))?;
    if out.status.success() {
        Ok(format!("Extracted {}", path.file_name().unwrap_or_default().to_string_lossy()))
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

pub fn pacman_owner(path: &Path) -> Result<String, String> {
    let out = Command::new("pacman").arg("-Qo").arg(path).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

pub fn open_terminal(dir: &Path) -> Result<(), String> {
    let term = std::env::var("TERMINAL").unwrap_or_else(|_| "kitty".to_string());
    Command::new(&term)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Failed to open {term}: {e}"))
}

pub fn open_xdg(path: &Path) -> Result<(), String> {
    Command::new("xdg-open")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("xdg-open failed: {e}"))
}

pub fn fuzzy_find(dir: &Path, query: &str) -> Result<Vec<PathBuf>, String> {
    let q = query.trim();
    let out = if Command::new("fd").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok() {
        let mut cmd = Command::new("fd");
        cmd.args(["--max-results", "200", "--color", "never"]);
        if !q.is_empty() {
            cmd.arg(q);
        }
        cmd.arg(dir).output()
    } else {
        let mut cmd = Command::new("find");
        cmd.arg(dir).args(["-maxdepth", "5"]);
        if !q.is_empty() {
            cmd.args(["-iname", &format!("*{q}*")]);
        }
        cmd.output()
    };
    let out = out.map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(text
        .lines()
        .filter(|l| !l.is_empty())
        .take(200)
        .map(PathBuf::from)
        .collect())
}

pub fn is_text_like(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(
        ext.as_str(),
        "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "json" | "jsonc" | "toml" | "yaml" | "yml"
            | "md" | "txt" | "sh" | "bash" | "zsh" | "fish" | "c" | "h" | "cpp" | "hpp" | "go"
            | "html" | "css" | "conf" | "ini" | "service" | "rules" | "log" | "csv" | "xml"
    )
}

pub fn is_image_file(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg" | "avif" | "tiff" | "ico" | "jxl"
    )
}

pub fn is_video_file(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(
        ext.as_str(),
        "mp4" | "mkv" | "webm" | "avi" | "mov" | "flv" | "m4v" | "ts" | "mpg" | "mpeg" | "wmv"
    )
}

pub fn is_archive_file(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "zip" | "tar" | "gz" | "xz" | "zst" | "7z" | "bz2" | "tgz")
}

pub fn open_image(path: &Path, viewer: &str, slideshow_secs: u64, slideshow: bool) -> Result<(), String> {
    let bin = if command_exists(viewer) {
        viewer
    } else if command_exists("swayimg") {
        "swayimg"
    } else if command_exists("imv") {
        "imv"
    } else if command_exists("feh") {
        "feh"
    } else {
        return open_xdg(path);
    };

    let mut cmd = Command::new(bin);
    if slideshow {
        if bin == "swayimg" {
            cmd.args(["--slideshow", &format!("--slideshow-time={slideshow_secs}")]);
        } else if bin == "imv" {
            cmd.args(["-t", &slideshow_secs.to_string()]);
        } else if bin == "feh" {
            cmd.args(["-D", &slideshow_secs.to_string()]);
        }
    }
    cmd.arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Failed to open {bin}: {e}"))
}

#[allow(dead_code)]
pub fn open_video(
    path: &Path,
    player: &str,
    loop_play: bool,
    mute: bool,
    hwdec: bool,
) -> Result<(), String> {
    let bin = if command_exists(player) {
        player
    } else if command_exists("mpv") {
        "mpv"
    } else if command_exists("vlc") {
        "vlc"
    } else {
        return open_xdg(path);
    };

    let mut cmd = Command::new(bin);
    if bin == "mpv" {
        if loop_play {
            cmd.arg("--loop=inf");
        }
        if mute {
            cmd.arg("--mute=yes");
        }
        if hwdec {
            cmd.arg("--hwdec=auto");
        }
    } else if bin == "vlc" && loop_play {
        cmd.arg("--loop");
    }
    cmd.arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Failed to open {bin}: {e}"))
}

fn command_exists(bin: &str) -> bool {
    !bin.is_empty()
        && Command::new("which")
            .arg(bin)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
}

#[derive(Debug, Clone)]
pub struct DiskEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size: u64,
    pub file_count: usize,
    pub scanning: bool,
}

struct FolderStats {
    size: AtomicU64,
    files: AtomicUsize,
    pending: AtomicUsize,
}

fn scan_one_dir(
    idx: usize,
    dir: &Path,
    depth: usize,
    root_dev: u64,
    stats: &[FolderStats],
    queue: &std::sync::Mutex<Vec<(usize, PathBuf, usize)>>,
    cancel: &AtomicBool,
) {
    if cancel.load(AtomicOrdering::Relaxed) {
        stats[idx].pending.fetch_sub(1, AtomicOrdering::Release);
        return;
    }
    if matches!(dir.to_str(), Some("/proc" | "/sys" | "/dev" | "/run")) {
        stats[idx].pending.fetch_sub(1, AtomicOrdering::Release);
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        stats[idx].pending.fetch_sub(1, AtomicOrdering::Release);
        return;
    };

    let mut subdirs = Vec::new();
    let mut local_bytes = 0u64;
    let mut local_files = 0usize;

    for ent in rd.flatten() {
        let Ok(ft) = ent.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            let p = ent.path();
            if depth < 2 {
                if let Ok(m) = fs::symlink_metadata(&p) {
                    if m.dev() != root_dev {
                        continue;
                    }
                }
            }
            subdirs.push((idx, p, depth + 1));
        } else if let Ok(meta) = ent.metadata() {
            local_bytes = local_bytes.saturating_add(meta.len());
            local_files = local_files.saturating_add(1);
        }
    }

    if local_bytes > 0 {
        stats[idx].size.fetch_add(local_bytes, AtomicOrdering::Relaxed);
    }
    if local_files > 0 {
        stats[idx].files.fetch_add(local_files, AtomicOrdering::Relaxed);
    }

    if !subdirs.is_empty() {
        stats[idx].pending.fetch_add(subdirs.len(), AtomicOrdering::Relaxed);
        let mut q = queue.lock().unwrap();
        q.extend(subdirs);
    }
    stats[idx].pending.fetch_sub(1, AtomicOrdering::Release);
}

/// Scan direct folders and files in `root` using a work-stealing thread pool
/// across all subdirectories, streaming sorted snapshots every ~80ms.
pub fn scan_disk_usage_stream<F>(root: &Path, cancel: Arc<AtomicBool>, mut on_progress: F)
where
    F: FnMut(Vec<DiskEntry>, u64, bool),
{
    let Ok(root_meta) = fs::metadata(root) else {
        on_progress(Vec::new(), 0, true);
        return;
    };
    let root_dev = root_meta.dev();
    let Ok(rd) = fs::read_dir(root) else {
        on_progress(Vec::new(), 0, true);
        return;
    };

    let mut file_entries = Vec::new();
    let mut dir_meta: Vec<(String, PathBuf)> = Vec::new();
    for ent in rd.flatten() {
        let Ok(ft) = ent.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let path = ent.path();
        let name = ent.file_name().to_string_lossy().into_owned();
        if ft.is_dir() {
            if let Ok(m) = fs::symlink_metadata(&path) {
                if m.dev() != root_dev {
                    continue;
                }
            }
            dir_meta.push((name, path));
        } else if let Ok(meta) = ent.metadata() {
            file_entries.push(DiskEntry {
                name,
                path,
                is_dir: false,
                size: meta.len(),
                file_count: 1,
                scanning: false,
            });
        }
    }

    if dir_meta.is_empty() {
        let total: u64 = file_entries.iter().map(|e| e.size).sum();
        file_entries.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
        on_progress(file_entries, total, true);
        return;
    }

    let stats: Vec<FolderStats> = (0..dir_meta.len())
        .map(|_| FolderStats {
            size: AtomicU64::new(0),
            files: AtomicUsize::new(0),
            pending: AtomicUsize::new(1),
        })
        .collect();

    let initial_work: Vec<(usize, PathBuf, usize)> = dir_meta
        .iter()
        .enumerate()
        .map(|(i, (_, p))| (i, p.clone(), 0))
        .collect();
    let queue = std::sync::Mutex::new(initial_work);

    let build_snapshot = |stats: &[FolderStats]| -> (Vec<DiskEntry>, u64, bool) {
        let mut list = file_entries.clone();
        let mut all_done = true;
        for (i, (name, path)) in dir_meta.iter().enumerate() {
            let is_scanning = stats[i].pending.load(AtomicOrdering::Acquire) > 0;
            if is_scanning {
                all_done = false;
            }
            list.push(DiskEntry {
                name: name.clone(),
                path: path.clone(),
                is_dir: true,
                size: stats[i].size.load(AtomicOrdering::Relaxed),
                file_count: stats[i].files.load(AtomicOrdering::Relaxed),
                scanning: is_scanning,
            });
        }
        let total: u64 = list.iter().map(|e| e.size).sum();
        list.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
        (list, total, all_done)
    };

    // Emit initial snapshot immediately (0ms)
    let (init_list, init_total, _) = build_snapshot(&stats);
    on_progress(init_list, init_total, false);

    let workers = std::thread::available_parallelism()
        .map(|n| n.get().clamp(4, 16))
        .unwrap_or(8);

    std::thread::scope(|s| {
        for _ in 0..workers {
            let queue = &queue;
            let stats = &stats;
            let cancel = &cancel;
            s.spawn(move || loop {
                if cancel.load(AtomicOrdering::Relaxed) {
                    break;
                }
                let item = {
                    let mut q = queue.lock().unwrap();
                    q.pop()
                };
                match item {
                    Some((idx, dir, depth)) => {
                        scan_one_dir(idx, &dir, depth, root_dev, stats, queue, cancel);
                    }
                    None => {
                        if stats.iter().all(|st| st.pending.load(AtomicOrdering::Acquire) == 0) {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(2));
                    }
                }
            });
        }

        loop {
            if cancel.load(AtomicOrdering::Relaxed) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(80));
            let (snap, total, all_done) = build_snapshot(&stats);
            on_progress(snap, total, all_done);
            if all_done {
                break;
            }
        }
    });
}

/// Copy selected paths to the Wayland system clipboard via `wl-copy` (non-blocking).
/// Single images are placed as image data so they paste directly into apps/browsers;
/// other files and multi-selections are placed as `text/uri-list`.
pub fn copy_to_system_clipboard(paths: &[PathBuf]) {
    if paths.is_empty() || !command_exists("wl-copy") {
        return;
    }
    if paths.len() == 1 && is_image_file(&paths[0]) {
        let p = &paths[0];
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        let mime = match ext.as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            "gif" => "image/gif",
            "bmp" => "image/bmp",
            "svg" => "image/svg+xml",
            _ => "image/png",
        };
        if let Ok(file) = fs::File::open(p) {
            let _ = Command::new("wl-copy")
                .args(["--type", mime])
                .stdin(Stdio::from(file))
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            return;
        }
    }
    let uris: String = paths
        .iter()
        .map(|p| {
            let abs = p.canonicalize().unwrap_or_else(|_| p.clone());
            format!("file://{}\n", abs.display())
        })
        .collect();
    if let Ok(mut child) = Command::new("wl-copy")
        .args(["--type", "text/uri-list"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            use std::io::Write;
            let _ = stdin.write_all(uris.as_bytes());
        }
    }
}
