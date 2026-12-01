use crate::config::{SortBy, SortConfig};
use chrono::{DateTime, Local};
use std::cmp::Ordering;
use std::ffi::CString;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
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

pub fn copy_paths(sources: &[PathBuf], dest_dir: &Path) -> Result<usize, String> {
    let mut count = 0;
    for src in sources {
        let Some(name) = src.file_name() else { continue };
        let dst = unique_dest(dest_dir.join(name));
        copy_recursive(src, &dst)?;
        count += 1;
    }
    Ok(count)
}

pub fn move_paths(sources: &[PathBuf], dest_dir: &Path) -> Result<usize, String> {
    let mut count = 0;
    for src in sources {
        let Some(name) = src.file_name() else { continue };
        let dst = dest_dir.join(name);
        if fs::rename(src, &dst).is_err() {
            copy_recursive(src, &dst)?;
            if src.is_dir() {
                fs::remove_dir_all(src).map_err(|e| e.to_string())?;
            } else {
                fs::remove_file(src).map_err(|e| e.to_string())?;
            }
        }
        count += 1;
    }
    Ok(count)
}

pub fn trash_paths(paths: &[PathBuf]) -> Result<usize, String> {
    if paths.is_empty() {
        return Ok(0);
    }
    if Command::new("trash-put").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok() {
        let st = Command::new("trash-put").args(paths).status().map_err(|e| e.to_string())?;
        if st.success() {
            return Ok(paths.len());
        }
        return Err("trash-put failed".to_string());
    }
    // Fallback: XDG Trash (~/.local/share/Trash)
    let home = std::env::var_os("HOME").map(PathBuf::from).ok_or("HOME unset")?;
    let files_dir = home.join(".local/share/Trash/files");
    let info_dir = home.join(".local/share/Trash/info");
    fs::create_dir_all(&files_dir).map_err(|e| e.to_string())?;
    fs::create_dir_all(&info_dir).map_err(|e| e.to_string())?;
    let now = Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
    for p in paths {
        let Some(name) = p.file_name() else { continue };
        let dst = unique_dest(files_dir.join(name));
        let trash_name = dst.file_name().unwrap().to_string_lossy();
        let info_path = info_dir.join(format!("{trash_name}.trashinfo"));
        let info_body = format!("[Trash Info]\nPath={}\nDeletionDate={now}\n", p.display());
        fs::write(&info_path, info_body).map_err(|e| e.to_string())?;
        move_paths(std::slice::from_ref(p), &files_dir)?;
    }
    Ok(paths.len())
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
