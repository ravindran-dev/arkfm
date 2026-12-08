use crate::config::{SortBy, SortConfig, TransferConfig};
use chrono::{DateTime, Local};
use std::cmp::Ordering;
use std::collections::VecDeque;
use std::ffi::CString;
use std::fs;
use std::io::{ErrorKind, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering as AtomicOrdering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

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

pub fn available_space(path: &Path) -> Option<u64> {
    let mut cur = Some(path);
    while let Some(p) = cur {
        if p.exists() {
            let cstr = CString::new(p.as_os_str().as_bytes()).ok()?;
            let mut vfs: libc::statvfs = unsafe { std::mem::zeroed() };
            let rc = unsafe { libc::statvfs(cstr.as_ptr(), &mut vfs) };
            if rc == 0 {
                return Some((vfs.f_bavail as u64).saturating_mul(vfs.f_frsize as u64));
            }
            return None;
        }
        cur = p.parent();
    }
    None
}

fn run_cmd_with_timeout(cmd: &mut Command, timeout: Duration) -> Result<Output, String> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = stdout_pipe {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut r) = stderr_pipe {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });

    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let stdout = out_handle.join().unwrap_or_default();
                let stderr = err_handle.join().unwrap_or_default();
                return Ok(Output {
                    status,
                    stdout,
                    stderr,
                });
            }
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    return Err(format!("Command timed out after {}s", timeout.as_secs()));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => return Err(e.to_string()),
        }
    }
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
    let mut cmd = Command::new("xdg-open");
    cmd.arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    // xdg-open may run the desktop viewer directly. Give that process a new
    // session so closing ArkFM's controlling terminal can't hang it up.
    // SAFETY: the post-fork callback only calls setsid and reads errno on failure.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() == -1 {
                Err(std::io::Error::last_os_error())
            } else {
                Ok(())
            }
        });
    }

    cmd.spawn()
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
        "mp4" | "mkv" | "webm" | "avi" | "mov" | "flv" | "m4v" | "ts" | "mpg" | "mpeg" | "wmv" | "3gp" | "mts"
    )
}

pub fn is_photo_file(path: &Path) -> bool {
    if is_image_file(path) {
        return true;
    }
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(
        ext.as_str(),
        "heic" | "heif" | "raw" | "cr2" | "cr3" | "nef" | "arw" | "dng" | "orf" | "rw2" | "raf" | "srw" | "tif"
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

// Keep depth-first work within each folder for locality. Rotate between
// top-level folders so a large tree cannot monopolize the scanner.
struct DiskScanQueue {
    folders: Vec<Vec<(PathBuf, usize)>>,
    ready: VecDeque<usize>,
}

impl DiskScanQueue {
    fn new(roots: impl Iterator<Item = PathBuf>) -> Self {
        let folders: Vec<_> = roots.map(|root| vec![(root, 0)]).collect();
        let ready = (0..folders.len()).collect();
        Self { folders, ready }
    }

    fn pop(&mut self) -> Option<(usize, PathBuf, usize)> {
        let index = self.ready.pop_front()?;
        let (path, depth) = self.folders[index].pop().expect("ready folder has work");
        if !self.folders[index].is_empty() {
            self.ready.push_back(index);
        }
        Some((index, path, depth))
    }

    fn push(&mut self, index: usize, children: Vec<(PathBuf, usize)>) {
        if self.folders[index].is_empty() {
            self.ready.push_back(index);
        }
        self.folders[index].extend(children);
    }
}

fn scan_one_dir(
    idx: usize,
    dir: &Path,
    depth: usize,
    root_dev: u64,
    stats: &[FolderStats],
    queue: &Mutex<DiskScanQueue>,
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

    for (item, ent) in rd.flatten().enumerate() {
        if item % 64 == 0 && cancel.load(AtomicOrdering::Relaxed) {
            break;
        }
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
            subdirs.push((p, depth + 1));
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

    if !subdirs.is_empty() && !cancel.load(AtomicOrdering::Relaxed) {
        stats[idx].pending.fetch_add(subdirs.len(), AtomicOrdering::Relaxed);
        queue.lock().unwrap().push(idx, subdirs);
    }
    stats[idx].pending.fetch_sub(1, AtomicOrdering::Release);
}

/// Scan direct folders and files in `root`, sharing traversal fairly between
/// folders and streaming sorted snapshots while the scan is active.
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
        if cancel.load(AtomicOrdering::Relaxed) {
            return;
        }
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

    let queue = Mutex::new(DiskScanQueue::new(dir_meta.iter().map(|(_, path)| path.clone())));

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
        // The last worker dropping its sender wakes the scanner immediately,
        // even when a small directory finishes before the next progress tick.
        let (worker, completion) = mpsc::channel::<()>();
        for _ in 0..workers {
            let queue = &queue;
            let stats = &stats;
            let cancel = &cancel;
            let worker = worker.clone();
            s.spawn(move || {
                let _worker = worker;
                loop {
                    if cancel.load(AtomicOrdering::Relaxed) {
                        break;
                    }
                    let item = queue.lock().unwrap().pop();
                    match item {
                        Some((idx, dir, depth)) => {
                            scan_one_dir(idx, &dir, depth, root_dev, stats, queue, cancel);
                        }
                        None => {
                            if stats.iter().all(|st| st.pending.load(AtomicOrdering::Acquire) == 0) {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(2));
                        }
                    }
                }
            });
        }
        drop(worker);

        loop {
            let _ = completion.recv_timeout(Duration::from_millis(80));
            if cancel.load(AtomicOrdering::Relaxed) {
                return;
            }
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

// =========================================================================
// Pendrives, Removable Drives & MTP Folder Discovery
// =========================================================================

#[derive(Debug, Clone)]
pub struct DriveInfo {
    pub name: String,
    pub label: String,
    pub dev_path: Option<PathBuf>,
    pub pk_dev_path: Option<PathBuf>,
    pub unix_device: Option<PathBuf>,
    pub mount_point: Option<PathBuf>,
    pub uri: Option<String>,
    pub fstype: String,
    pub size_bytes: u64,
    pub is_mtp: bool,
    pub healthy: bool,
    pub model: String,
}

impl DriveInfo {
    pub fn display_name(&self) -> String {
        if !self.label.is_empty() {
            self.label.clone()
        } else if let Some(mp) = &self.mount_point {
            mp.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| self.name.clone())
        } else if !self.model.is_empty() {
            format!("{} ({})", self.model, self.name)
        } else {
            self.name.clone()
        }
    }

    pub fn unique_key(&self) -> String {
        if let Some(u) = &self.uri {
            u.clone()
        } else if let Some(d) = &self.dev_path {
            d.display().to_string()
        } else if let Some(m) = &self.mount_point {
            m.display().to_string()
        } else {
            self.name.clone()
        }
    }
}

fn parse_lsblk_pairs(line: &str) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let key_start = i;
        while i < bytes.len() && bytes[i] != b'=' {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let key = line[key_start..i].to_string();
        i += 1; // '='
        if i < bytes.len() && bytes[i] == b'"' {
            i += 1;
            let mut val = String::new();
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    val.push(bytes[i + 1] as char);
                    i += 2;
                } else if bytes[i] == b'"' {
                    i += 1;
                    break;
                } else {
                    val.push(bytes[i] as char);
                    i += 1;
                }
            }
            map.insert(key, val);
        } else {
            let val_start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            map.insert(key, line[val_start..i].to_string());
        }
    }
    map
}

fn is_system_mount(mp: &str) -> bool {
    matches!(
        mp,
        "/" | "/boot" | "/boot/efi" | "/home" | "/var" | "/usr" | "/etc" | "[SWAP]"
    )
}

pub fn list_removable_drives() -> Vec<DriveInfo> {
    use std::collections::{HashMap, HashSet};

    let mut drives = Vec::new();
    let mut seen_mounts: HashSet<PathBuf> = HashSet::new();

    if let Ok(out) = run_cmd_with_timeout(
        Command::new("lsblk").args([
            "-P",
            "-b",
            "-o",
            "NAME,PKNAME,PATH,LABEL,SIZE,RM,HOTPLUG,MOUNTPOINT,FSTYPE,TRAN,MODEL",
        ]),
        Duration::from_secs(6),
    ) {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            let rows: Vec<HashMap<String, String>> = text
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(parse_lsblk_pairs)
                .collect();

            let mut disk_meta: HashMap<String, (String, bool, String)> = HashMap::new();
            let mut sys_disks: HashSet<String> = HashSet::new();

            for r in &rows {
                let name = r.get("NAME").cloned().unwrap_or_default();
                let pk = r.get("PKNAME").cloned().unwrap_or_default();
                let mp = r.get("MOUNTPOINT").cloned().unwrap_or_default();
                if pk.is_empty() && !name.is_empty() {
                    let tran = r.get("TRAN").cloned().unwrap_or_default();
                    let rm = r.get("RM").map(|v| v == "1").unwrap_or(false);
                    let model = r.get("MODEL").cloned().unwrap_or_default().trim().to_string();
                    disk_meta.insert(name.clone(), (tran, rm, model));
                }
                if is_system_mount(&mp) {
                    if !pk.is_empty() {
                        sys_disks.insert(pk);
                    } else if !name.is_empty() {
                        sys_disks.insert(name);
                    }
                }
            }

            for r in &rows {
                let name = r.get("NAME").cloned().unwrap_or_default();
                let pk = r.get("PKNAME").cloned().unwrap_or_default();
                let path_s = r.get("PATH").cloned().unwrap_or_default();
                let label = r.get("LABEL").cloned().unwrap_or_default().trim().to_string();
                let size_bytes = r.get("SIZE").and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
                let rm = r.get("RM").map(|v| v == "1").unwrap_or(false);
                let hotplug = r.get("HOTPLUG").map(|v| v == "1").unwrap_or(false);
                let mp_s = r.get("MOUNTPOINT").cloned().unwrap_or_default();
                let fstype = r.get("FSTYPE").cloned().unwrap_or_default();
                let own_tran = r.get("TRAN").cloned().unwrap_or_default();

                if fstype.is_empty() || fstype == "swap" || is_system_mount(&mp_s) {
                    continue;
                }

                let (parent_tran, parent_rm, parent_model) = if !pk.is_empty() {
                    disk_meta.get(&pk).cloned().unwrap_or_default()
                } else {
                    (
                        own_tran.clone(),
                        rm,
                        r.get("MODEL").cloned().unwrap_or_default().trim().to_string(),
                    )
                };

                let is_media_mount = mp_s.starts_with("/run/media/")
                    || mp_s.starts_with("/media/")
                    || mp_s.starts_with("/mnt/");
                let on_sys_disk = (!pk.is_empty() && sys_disks.contains(&pk)) || sys_disks.contains(&name);
                let is_usb = parent_tran == "usb" || own_tran == "usb";
                let is_removable = rm || parent_rm || hotplug || is_usb;

                // Never expose partitions on the active OS disk (e.g. USB SSD hosting / and /home)
                // unless explicitly mounted under /run/media, /media, or /mnt.
                if on_sys_disk && !is_media_mount {
                    continue;
                }
                // Skip internal fixed NVMe/SATA partitions unless explicitly mounted in media/mnt.
                if !is_removable && !is_media_mount {
                    continue;
                }
                // Skip tiny EFI/reserved partitions on unmounted drives.
                if mp_s.is_empty() && size_bytes < 32 * 1024 * 1024 {
                    continue;
                }

                let mount_point = if mp_s.is_empty() {
                    None
                } else {
                    let p = PathBuf::from(&mp_s);
                    seen_mounts.insert(p.clone());
                    Some(p)
                };
                let pk_dev_path = if !pk.is_empty() {
                    Some(PathBuf::from(format!("/dev/{pk}")))
                } else {
                    None
                };

                let healthy = mount_point
                    .as_ref()
                    .map(|p| fs::read_dir(p).is_ok())
                    .unwrap_or(true);
                drives.push(DriveInfo {
                    name,
                    label,
                    dev_path: Some(PathBuf::from(path_s)),
                    pk_dev_path,
                    unix_device: None,
                    mount_point,
                    uri: None,
                    fstype,
                    size_bytes,
                    is_mtp: false,
                    healthy,
                    model: parent_model,
                });
            }
        }
    }

    let user = std::env::var("USER").unwrap_or_default();
    let uid = unsafe { libc::getuid() };
    let gvfs_root = PathBuf::from(format!("/run/user/{uid}/gvfs"));
    let runtime_mtp_root = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{uid}")))
        .join("arkfm-mtp");

    // Parse GIO volumes for unmounted/mounted MTP & PTP phones (e.g., Android CPH2603)
    if command_exists("gio") {
        if let Ok(out) = run_cmd_with_timeout(
            Command::new("gio").args(["mount", "-li"]),
            Duration::from_secs(6),
        ) {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                for d in parse_gio_mtp_volumes(&text, &gvfs_root) {
                    if let Some(mp) = &d.mount_point {
                        seen_mounts.insert(mp.clone());
                    }
                    drives.push(d);
                }
            }
        }
    }

    // Also include GVFS / MTP mounts already mounted and any folders under /run/media/$USER, /media, /mnt
    let scan_roots = [
        (PathBuf::from(format!("/run/media/{user}")), false),
        (PathBuf::from("/media"), false),
        (PathBuf::from("/mnt"), false),
        (gvfs_root, true),
        (runtime_mtp_root, true),
    ];

    for (root, is_mtp) in scan_roots {
        if let Ok(rd) = fs::read_dir(&root) {
            for ent in rd.flatten() {
                let p = ent.path();
                if !p.is_dir() || seen_mounts.contains(&p) {
                    continue;
                }
                seen_mounts.insert(p.clone());
                let raw_name = ent.file_name().to_string_lossy().into_owned();
                let label = if is_mtp && raw_name.starts_with("mtp:") {
                    format!("Phone ({})", raw_name.trim_start_matches("mtp:host="))
                } else {
                    raw_name.clone()
                };
                let healthy = fs::read_dir(&p).is_ok();
                let size_bytes = if healthy {
                    disk_usage(&p).map(|(_, tot)| tot).unwrap_or(0)
                } else {
                    0
                };
                drives.push(DriveInfo {
                    name: raw_name,
                    label,
                    dev_path: None,
                    pk_dev_path: None,
                    unix_device: None,
                    mount_point: Some(p),
                    uri: None,
                    fstype: if is_mtp { "mtp".into() } else { "mount".into() },
                    size_bytes,
                    is_mtp,
                    healthy,
                    model: String::new(),
                });
            }
        }
    }

    drives.sort_by(|a, b| {
        b.mount_point
            .is_some()
            .cmp(&a.mount_point.is_some())
            .then_with(|| a.display_name().to_lowercase().cmp(&b.display_name().to_lowercase()))
    });
    drives
}

fn gvfs_dir_from_uri(uri: &str) -> Option<String> {
    let (scheme, rest) = uri.split_once("://")?;
    let host = rest.trim_matches('/');
    if host.is_empty() {
        return None;
    }
    Some(format!("{scheme}:host={host}"))
}

fn parse_gio_mtp_volumes(text: &str, gvfs_root: &Path) -> Vec<DriveInfo> {
    let mut out = Vec::new();
    let mut cur_name = String::new();
    let mut cur_type = String::new();
    let mut cur_uri: Option<String> = None;
    let mut cur_unix_dev: Option<PathBuf> = None;

    let flush = |name: &str,
                 typ: &str,
                 uri: &Option<String>,
                 unix_dev: &Option<PathBuf>,
                 out: &mut Vec<DriveInfo>| {
        let Some(u) = uri else { return };
        let is_phone = u.starts_with("mtp://")
            || u.starts_with("gphoto2://")
            || typ.contains("MTP")
            || typ.contains("GPhoto2");
        if !is_phone {
            return;
        }
        let scheme = u.split("://").next().unwrap_or("mtp").to_string();
        let mount_point = gvfs_dir_from_uri(u)
            .map(|dir| gvfs_root.join(dir))
            .filter(|p| p.is_dir());
        let healthy = mount_point
            .as_ref()
            .map(|p| fs::read_dir(p).is_ok())
            .unwrap_or(true);
        let size_bytes = if healthy {
            mount_point
                .as_ref()
                .and_then(|p| disk_usage(p))
                .map(|(_, tot)| tot)
                .unwrap_or(0)
        } else {
            0
        };
        let label = if name.trim().is_empty() {
            "Phone".to_string()
        } else {
            name.trim().to_string()
        };
        out.push(DriveInfo {
            name: label.clone(),
            label,
            dev_path: None,
            pk_dev_path: None,
            unix_device: unix_dev.clone(),
            mount_point,
            uri: Some(u.clone()),
            fstype: scheme,
            size_bytes,
            is_mtp: true,
            healthy,
            model: "Phone".into(),
        });
    };

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if let Some(rest) = line.strip_prefix("Volume(") {
            flush(&cur_name, &cur_type, &cur_uri, &cur_unix_dev, &mut out);
            cur_name = rest
                .split_once("):")
                .map(|(_, r)| r.trim().to_string())
                .unwrap_or_default();
            cur_type.clear();
            cur_uri = None;
            cur_unix_dev = None;
        } else if line.starts_with("Drive(") {
            flush(&cur_name, &cur_type, &cur_uri, &cur_unix_dev, &mut out);
            cur_name.clear();
            cur_type.clear();
            cur_uri = None;
            cur_unix_dev = None;
        } else if let Some(t) = line.strip_prefix("Type:") {
            if cur_type.is_empty() {
                cur_type = t.trim().to_string();
            }
        } else if let Some(u) = line.strip_prefix("activation_root=") {
            cur_uri = Some(u.trim().to_string());
        } else if let Some(ud) = line.strip_prefix("unix-device:") {
            let cleaned = ud.trim().trim_matches('\'').trim_matches('"').trim();
            if !cleaned.is_empty() {
                cur_unix_dev = Some(PathBuf::from(cleaned));
            }
        }
    }
    flush(&cur_name, &cur_type, &cur_uri, &cur_unix_dev, &mut out);
    out
}

fn is_transient_mount_err(err: &str) -> bool {
    let low = err.to_lowercase();
    low.contains("busy")
        || low.contains("libusb")
        || low.contains("could not open")
        || low.contains("claim")
        || low.contains("timed out")
        || low.contains("temporarily")
}

pub fn mount_mtp_drive(
    uri: &str,
    unix_dev: Option<&Path>,
    timeout_secs: u64,
    retries: u8,
) -> Result<PathBuf, String> {
    let timeout = Duration::from_secs(timeout_secs.max(5));
    let uid = unsafe { libc::getuid() };
    let gvfs_root = PathBuf::from(format!("/run/user/{uid}/gvfs"));
    let expected = gvfs_dir_from_uri(uri).map(|d| gvfs_root.join(d));

    // If a stale/broken GVFS mount already sits there, clean it up first.
    if let Some(ref p) = expected {
        if p.exists() && fs::read_dir(p).is_err() {
            let _ = run_cmd_with_timeout(
                Command::new("gio").args(["mount", "-u", uri]),
                Duration::from_secs(4),
            );
        }
    }

    let mut last_err = String::new();
    let attempts = (retries as usize) + 1;
    for attempt in 0..attempts {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(500 * attempt as u64));
        }
        match run_cmd_with_timeout(Command::new("gio").args(["mount", uri]), timeout) {
            Ok(out) if out.status.success() => {
                last_err.clear();
                break;
            }
            Ok(out) => {
                last_err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                if last_err.to_lowercase().contains("already mounted") {
                    last_err.clear();
                    break;
                }
                if !is_transient_mount_err(&last_err) {
                    break;
                }
            }
            Err(e) => {
                last_err = e;
            }
        }
    }

    // Fallback 1: mount by unix-device via `gio mount -d` if URI mount failed
    if !last_err.is_empty() {
        if let Some(dev) = unix_dev {
            if let Ok(out) = run_cmd_with_timeout(
                Command::new("gio").args(["mount", "-d"]).arg(dev),
                timeout,
            ) {
                if out.status.success() {
                    last_err.clear();
                }
            }
        }
    }

    // Fallback 2: simple-mtpfs FUSE mount if available
    if !last_err.is_empty() && command_exists("simple-mtpfs") {
        let rt_dir = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(format!("/run/user/{uid}")))
            .join("arkfm-mtp")
            .join("phone");
        let _ = fs::create_dir_all(&rt_dir);
        if let Ok(out) = run_cmd_with_timeout(
            Command::new("simple-mtpfs").arg(&rt_dir),
            timeout,
        ) {
            if out.status.success() && fs::read_dir(&rt_dir).is_ok() {
                return Ok(rt_dir);
            }
        }
    }

    if !last_err.is_empty() {
        return Err(format!(
            "{last_err} (unlock phone & select 'File Transfer (MTP)')"
        ));
    }

    for _ in 0..20 {
        if let Some(ref p) = expected {
            if p.is_dir() && fs::read_dir(p).is_ok() {
                return Ok(p.clone());
            }
        }
        if let Ok(rd) = fs::read_dir(&gvfs_root) {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.is_dir() {
                    let nm = ent.file_name().to_string_lossy().into_owned();
                    if (nm.starts_with("mtp:") || nm.starts_with("gphoto2:"))
                        && fs::read_dir(&p).is_ok()
                    {
                        return Ok(p);
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("Phone mounted, but storage is inaccessible — unlock screen and allow 'File Transfer'".into())
}

pub fn mount_drive(dev_path: &Path, timeout_secs: u64, retries: u8) -> Result<PathBuf, String> {
    let timeout = Duration::from_secs(timeout_secs.max(5));
    let mut last_err = String::new();

    for attempt in 0..=((retries as usize).min(3)) {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(400 * attempt as u64));
        }
        if command_exists("udisksctl") {
            match run_cmd_with_timeout(
                Command::new("udisksctl")
                    .args(["mount", "--no-user-interaction", "-b"])
                    .arg(dev_path),
                timeout,
            ) {
                Ok(out) if out.status.success() => {
                    let stdout = String::from_utf8_lossy(&out.stdout);
                    if let Some(idx) = stdout.find(" at ") {
                        let mp = stdout[idx + 4..].trim().trim_end_matches('.');
                        if !mp.is_empty() {
                            return Ok(PathBuf::from(mp));
                        }
                    }
                    last_err.clear();
                    break;
                }
                Ok(out) => {
                    last_err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                    if last_err.to_lowercase().contains("already mounted") {
                        last_err.clear();
                        break;
                    }
                    if !is_transient_mount_err(&last_err) {
                        break;
                    }
                }
                Err(e) => last_err = e,
            }
        } else {
            last_err = "udisksctl not found".into();
            break;
        }
    }

    // Fallback: gio mount -d <dev_path>
    if !last_err.is_empty() && command_exists("gio") {
        if let Ok(out) = run_cmd_with_timeout(
            Command::new("gio").args(["mount", "-d"]).arg(dev_path),
            timeout,
        ) {
            if out.status.success() {
                last_err.clear();
            }
        }
    }

    for d in list_removable_drives() {
        if d.dev_path.as_deref() == Some(dev_path) {
            if let Some(mp) = d.mount_point {
                return Ok(mp);
            }
        }
    }
    Err(if last_err.is_empty() {
        "Mounted drive, but mountpoint was not reported".into()
    } else {
        last_err
    })
}

pub fn unmount_drive(drive: &DriveInfo, power_off: bool, timeout_secs: u64) -> Result<String, String> {
    let timeout = Duration::from_secs(timeout_secs.max(5));
    // Flush OS dirty writeback buffers before unmounting pendrive/SD storage
    let _ = run_cmd_with_timeout(&mut Command::new("sync"), Duration::from_secs(10));

    if let Some(dev) = &drive.dev_path {
        if drive.mount_point.is_some() {
            let mut unmounted = false;
            let mut last_err = String::new();
            for attempt in 0..2 {
                if attempt > 0 {
                    std::thread::sleep(Duration::from_millis(500));
                }
                if command_exists("udisksctl") {
                    match run_cmd_with_timeout(
                        Command::new("udisksctl")
                            .args(["unmount", "--no-user-interaction", "-b"])
                            .arg(dev),
                        timeout,
                    ) {
                        Ok(out) if out.status.success() => {
                            unmounted = true;
                            break;
                        }
                        Ok(out) => {
                            last_err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                        }
                        Err(e) => last_err = e,
                    }
                }
            }
            // Fallback: gio mount -u <mount_point>
            if !unmounted && command_exists("gio") {
                if let Some(mp) = &drive.mount_point {
                    if let Ok(out) = run_cmd_with_timeout(
                        Command::new("gio").args(["mount", "-u"]).arg(mp),
                        timeout,
                    ) {
                        if out.status.success() {
                            unmounted = true;
                        }
                    }
                }
            }
            if !unmounted {
                return Err(if last_err.is_empty() {
                    "Unmount failed (drive busy — close open files/terminals on it)".into()
                } else {
                    last_err
                });
            }
        }
        if power_off {
            let target = drive.pk_dev_path.as_deref().unwrap_or(dev.as_path());
            if let Ok(res) = run_cmd_with_timeout(
                Command::new("udisksctl")
                    .args(["power-off", "--no-user-interaction", "-b"])
                    .arg(target),
                timeout,
            ) {
                if !res.status.success() {
                    let err = String::from_utf8_lossy(&res.stderr).trim().to_string();
                    return Ok(format!(
                        "Unmounted {} (power-off note: {})",
                        drive.display_name(),
                        err
                    ));
                }
            }
            return Ok(format!("Safely ejected {}", drive.display_name()));
        }
        return Ok(format!("Unmounted {}", drive.display_name()));
    }
    if let Some(uri) = &drive.uri {
        if command_exists("gio") {
            if let Ok(out) = run_cmd_with_timeout(
                Command::new("gio").args(["mount", "-u", uri]),
                timeout,
            ) {
                if out.status.success() {
                    return Ok(format!("Unmounted {}", drive.display_name()));
                }
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                if !err.is_empty() {
                    return Err(err);
                }
            }
        }
    }
    if let Some(mp) = &drive.mount_point {
        if drive.is_mtp && command_exists("gio") {
            if let Ok(out) = run_cmd_with_timeout(
                Command::new("gio").args(["mount", "-u"]).arg(mp),
                timeout,
            ) {
                if out.status.success() {
                    return Ok(format!("Unmounted {}", drive.display_name()));
                }
            }
        }
        if command_exists("fusermount3") {
            if let Ok(out) = run_cmd_with_timeout(
                Command::new("fusermount3").args(["-u"]).arg(mp),
                timeout,
            ) {
                if out.status.success() {
                    return Ok(format!("Unmounted {}", drive.display_name()));
                }
            }
        }
    }
    Err("No block device or mount URI associated with this folder".into())
}

// =========================================================================
// Photo & Data Transfer Engine (Streaming Chunked Copy + Date Organization)
// =========================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferFilter {
    PhotosAndVideos,
    PhotosOnly,
    AllFiles,
}

impl TransferFilter {
    pub fn label(self) -> &'static str {
        match self {
            TransferFilter::PhotosAndVideos => "Photos & Videos",
            TransferFilter::PhotosOnly => "Photos Only",
            TransferFilter::AllFiles => "All Files",
        }
    }

    pub fn next(self) -> Self {
        match self {
            TransferFilter::PhotosAndVideos => TransferFilter::PhotosOnly,
            TransferFilter::PhotosOnly => TransferFilter::AllFiles,
            TransferFilter::AllFiles => TransferFilter::PhotosAndVideos,
        }
    }

    pub fn matches(self, path: &Path) -> bool {
        match self {
            TransferFilter::PhotosAndVideos => is_photo_file(path) || is_video_file(path),
            TransferFilter::PhotosOnly => is_photo_file(path),
            TransferFilter::AllFiles => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferOrg {
    ByDate,
    ByMonth,
    Flat,
    PreserveTree,
}

impl TransferOrg {
    pub fn label(self) -> &'static str {
        match self {
            TransferOrg::ByDate => "By Date (YYYY/YYYY-MM-DD)",
            TransferOrg::ByMonth => "By Month (YYYY-MM)",
            TransferOrg::Flat => "Flat (Single Folder)",
            TransferOrg::PreserveTree => "Preserve Folder Tree",
        }
    }

    pub fn next(self) -> Self {
        match self {
            TransferOrg::ByDate => TransferOrg::ByMonth,
            TransferOrg::ByMonth => TransferOrg::Flat,
            TransferOrg::Flat => TransferOrg::PreserveTree,
            TransferOrg::PreserveTree => TransferOrg::ByDate,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuplicatePolicy {
    SkipSameSize,
    Rename,
    Overwrite,
}

impl DuplicatePolicy {
    pub fn label(self) -> &'static str {
        match self {
            DuplicatePolicy::SkipSameSize => "Skip Existing (Same Size)",
            DuplicatePolicy::Rename => "Keep Both (_copyN)",
            DuplicatePolicy::Overwrite => "Overwrite Existing",
        }
    }

    pub fn next(self) -> Self {
        match self {
            DuplicatePolicy::SkipSameSize => DuplicatePolicy::Rename,
            DuplicatePolicy::Rename => DuplicatePolicy::Overwrite,
            DuplicatePolicy::Overwrite => DuplicatePolicy::SkipSameSize,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TransferItem {
    pub src: PathBuf,
    pub rel: PathBuf,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

pub const CANCEL_NONE: u8 = 0;
pub const CANCEL_ROLLBACK: u8 = 1;
pub const CANCEL_KEEP: u8 = 2;

#[derive(Debug, Clone)]
pub struct TransferProgress {
    pub job_title: String,
    pub phase: String,
    pub dest_dir: PathBuf,
    pub current_file: String,
    pub files_done: usize,
    pub files_total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub skipped: usize,
    pub speed_bps: f64,
    pub eta_secs: u64,
    pub done: bool,
}

#[derive(Debug, Clone)]
pub struct TransferOutcome {
    pub pairs: Vec<(PathBuf, PathBuf)>,
    pub skipped: usize,
    pub partial_kept: bool,
}

#[derive(Debug, Clone)]
pub struct TransferScanSummary {
    pub items: Vec<TransferItem>,
    pub total_bytes: u64,
    pub photo_count: usize,
    pub video_count: usize,
    pub other_count: usize,
}

fn collect_transfer_walk(
    base_root: &Path,
    cur: &Path,
    filter: TransferFilter,
    out: &mut Vec<TransferItem>,
) {
    let Ok(rd) = fs::read_dir(cur) else { return };
    for ent in rd.flatten() {
        let p = ent.path();
        let name = ent.file_name().to_string_lossy().into_owned();
        if filter != TransferFilter::AllFiles && name.starts_with('.') {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&p) else { continue };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            collect_transfer_walk(base_root, &p, filter, out);
        } else if meta.is_file() && filter.matches(&p) {
            let rel = p.strip_prefix(base_root).unwrap_or(&p).to_path_buf();
            out.push(TransferItem {
                src: p,
                rel,
                size: meta.len(),
                modified: meta.modified().ok(),
            });
        }
    }
}

pub fn scan_transfer_sources(sources: &[PathBuf], filter: TransferFilter) -> TransferScanSummary {
    let mut items = Vec::new();
    for src in sources {
        let Ok(meta) = fs::symlink_metadata(src) else { continue };
        if meta.is_dir() {
            let base = src.parent().unwrap_or(src);
            collect_transfer_walk(base, src, filter, &mut items);
        } else if meta.is_file() && filter.matches(src) {
            let rel = src
                .file_name()
                .map(PathBuf::from)
                .unwrap_or_else(|| src.clone());
            items.push(TransferItem {
                src: src.clone(),
                rel,
                size: meta.len(),
                modified: meta.modified().ok(),
            });
        }
    }

    let mut total_bytes = 0u64;
    let mut photo_count = 0usize;
    let mut video_count = 0usize;
    let mut other_count = 0usize;

    for it in &items {
        total_bytes = total_bytes.saturating_add(it.size);
        if is_photo_file(&it.src) {
            photo_count += 1;
        } else if is_video_file(&it.src) {
            video_count += 1;
        } else {
            other_count += 1;
        }
    }

    TransferScanSummary {
        items,
        total_bytes,
        photo_count,
        video_count,
        other_count,
    }
}

pub fn resolve_transfer_dest(dest_root: &Path, item: &TransferItem, org: TransferOrg) -> PathBuf {
    let file_name = item
        .src
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    match org {
        TransferOrg::ByDate => {
            let dt: DateTime<Local> = item.modified.unwrap_or_else(SystemTime::now).into();
            let year = dt.format("%Y").to_string();
            let day = dt.format("%Y-%m-%d").to_string();
            dest_root.join(year).join(day).join(file_name)
        }
        TransferOrg::ByMonth => {
            let dt: DateTime<Local> = item.modified.unwrap_or_else(SystemTime::now).into();
            let ym = dt.format("%Y-%m").to_string();
            dest_root.join(ym).join(file_name)
        }
        TransferOrg::Flat => dest_root.join(file_name),
        TransferOrg::PreserveTree => dest_root.join(&item.rel),
    }
}

fn ensure_dir_tracked(dir: &Path, created_dirs: &mut Vec<PathBuf>) -> Result<(), String> {
    if dir.exists() {
        return Ok(());
    }
    let mut missing = Vec::new();
    let mut cur = Some(dir);
    while let Some(p) = cur {
        if p.exists() {
            break;
        }
        missing.push(p.to_path_buf());
        cur = p.parent();
    }
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for p in missing.into_iter().rev() {
        created_dirs.push(p);
    }
    Ok(())
}

fn staging_path_for(dst: &Path) -> PathBuf {
    let parent = dst.parent().unwrap_or_else(|| Path::new("."));
    let fname = dst
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    parent.join(format!(".{fname}.arkfm.part.{}", std::process::id()))
}

fn is_gvfs_path(p: &Path) -> bool {
    let s = p.to_string_lossy();
    s.contains("/gvfs/")
}

fn stream_copy_raw<F>(
    src: &Path,
    dst: &Path,
    expected_size: u64,
    sync_on_commit: bool,
    verify_size: bool,
    cancel: &AtomicU8,
    on_bytes: &mut F,
) -> Result<u64, String>
where
    F: FnMut(u64),
{
    use std::io::Write;

    let mut reader = fs::File::open(src).map_err(|e| format!("{}: {e}", src.display()))?;
    let mut writer = fs::File::create(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    let mut buf = vec![0u8; 1024 * 1024];
    let mut written = 0u64;

    loop {
        if cancel.load(AtomicOrdering::Relaxed) != CANCEL_NONE {
            drop(writer);
            let _ = fs::remove_file(dst);
            return Err("Transfer cancelled".into());
        }
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => {
                drop(writer);
                let _ = fs::remove_file(dst);
                return Err(format!("Read error ({}): {e}", src.display()));
            }
        };
        if let Err(e) = writer.write_all(&buf[..n]) {
            drop(writer);
            let _ = fs::remove_file(dst);
            return Err(format!("Write error ({}): {e}", dst.display()));
        }
        written = written.saturating_add(n as u64);
        on_bytes(n as u64);
    }

    if sync_on_commit {
        let _ = writer.sync_data();
    }
    drop(writer);

    if verify_size {
        let dst_len = fs::metadata(dst).map(|m| m.len()).unwrap_or(written);
        if written != expected_size || dst_len != expected_size {
            let _ = fs::remove_file(dst);
            return Err(format!(
                "Verification mismatch for {} (expected {}B, got {}B)",
                src.display(),
                expected_size,
                dst_len
            ));
        }
    }
    Ok(written)
}

fn copy_file_once_with_staging<F>(
    src: &Path,
    dst: &Path,
    expected_size: u64,
    opts: &TransferConfig,
    cancel: &AtomicU8,
    on_bytes: &mut F,
) -> Result<u64, String>
where
    F: FnMut(u64),
{
    if opts.atomic_staging {
        let part = staging_path_for(dst);
        match stream_copy_raw(
            src,
            &part,
            expected_size,
            opts.sync_on_commit,
            opts.verify_after_copy,
            cancel,
            on_bytes,
        ) {
            Ok(written) => {
                if fs::rename(&part, dst).is_ok() {
                    if let Ok(meta) = fs::metadata(src) {
                        let _ = fs::set_permissions(dst, meta.permissions());
                    }
                    return Ok(written);
                }
                // Fallback if target filesystem (e.g., GVFS/MTP FUSE) forbids rename over existing/hidden part
                let _ = fs::remove_file(&part);
            }
            Err(e) if cancel.load(AtomicOrdering::Relaxed) != CANCEL_NONE => return Err(e),
            Err(_) => {
                let _ = fs::remove_file(&part);
                // Fall through to direct/gio fallback if staging creation failed on FUSE
            }
        }
    }

    // Fallback / non-staged direct copy
    match stream_copy_raw(
        src,
        dst,
        expected_size,
        opts.sync_on_commit,
        opts.verify_after_copy,
        cancel,
        on_bytes,
    ) {
        Ok(written) => {
            if let Ok(meta) = fs::metadata(src) {
                let _ = fs::set_permissions(dst, meta.permissions());
            }
            Ok(written)
        }
        Err(e) => {
            if cancel.load(AtomicOrdering::Relaxed) == CANCEL_NONE
                && (is_gvfs_path(src) || is_gvfs_path(dst))
                && command_exists("gio")
            {
                // Fallback 2: `gio copy` talks directly to gvfsd over D-Bus
                if let Ok(out) = run_cmd_with_timeout(
                    Command::new("gio").args(["copy"]).arg(src).arg(dst),
                    Duration::from_secs(120),
                ) {
                    if out.status.success() {
                        let actual = fs::metadata(dst).map(|m| m.len()).unwrap_or(expected_size);
                        if !opts.verify_after_copy || actual == expected_size {
                            on_bytes(actual);
                            return Ok(actual);
                        }
                    }
                }
            }
            Err(e)
        }
    }
}

fn copy_file_reliable<F>(
    src: &Path,
    dst: &Path,
    expected_size: u64,
    opts: &TransferConfig,
    cancel: &AtomicU8,
    mut on_bytes: F,
) -> Result<(), String>
where
    F: FnMut(u64),
{
    let attempts = (opts.retry_count as usize).min(4) + 1;
    let mut last_err = String::new();
    for attempt in 0..attempts {
        if cancel.load(AtomicOrdering::Relaxed) != CANCEL_NONE {
            return Err("Transfer cancelled".into());
        }
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(400 * attempt as u64));
        }
        let mut attempt_bytes = 0u64;
        match copy_file_once_with_staging(src, dst, expected_size, opts, cancel, &mut |n| {
            attempt_bytes += n;
            on_bytes(n);
        }) {
            Ok(_) => return Ok(()),
            Err(e) => {
                last_err = e;
                if cancel.load(AtomicOrdering::Relaxed) != CANCEL_NONE {
                    return Err(last_err);
                }
                // Non-retryable disk full error: abort immediately so rollback can clean up
                if last_err.to_lowercase().contains("no space left") {
                    return Err(last_err);
                }
            }
        }
    }
    Err(last_err)
}

pub fn rollback_transfer_batch(committed_dsts: &[PathBuf], created_dirs: &[PathBuf]) -> usize {
    let mut removed = 0usize;
    for dst in committed_dsts.iter().rev() {
        if fs::remove_file(dst).is_ok() {
            removed += 1;
        }
    }
    for dir in created_dirs.iter().rev() {
        let _ = fs::remove_dir(dir);
    }
    removed
}

fn append_transfer_journal(status: &str, title: &str, dest: &Path, files: usize, bytes: u64, note: &str) {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| ".".into())).join(".local/state")
        })
        .join("arkfm");
    if fs::create_dir_all(&base).is_err() {
        return;
    }
    let log_path = base.join("transfer_history.log");
    let ts = Local::now().format("%Y-%m-%d %H:%M:%S");
    let line = format!(
        "[{ts}] {status:<11} files={files} bytes={} dest=\"{}\" job=\"{}\" {note}\n",
        format_bytes(bytes),
        dest.display(),
        title
    );
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(log_path) {
        use std::io::Write;
        let _ = f.write_all(line.as_bytes());
    }
}

pub fn run_transfer_job<F>(
    job_title: String,
    items: Vec<TransferItem>,
    dest_root: PathBuf,
    org: TransferOrg,
    is_move: bool,
    dup: DuplicatePolicy,
    opts: TransferConfig,
    cancel: Arc<AtomicU8>,
    mut on_progress: F,
) -> Result<TransferOutcome, String>
where
    F: FnMut(TransferProgress),
{
    let total_files = items.len();
    let total_bytes: u64 = items.iter().map(|i| i.size).sum();

    if opts.check_free_space && total_bytes > 0 {
        if let Some(avail) = available_space(&dest_root) {
            if total_bytes > avail {
                let msg = format!(
                    "Not enough free space on {}: need {}, available {}",
                    dest_root.display(),
                    format_bytes(total_bytes),
                    format_bytes(avail)
                );
                append_transfer_journal("PREFLIGHT", &job_title, &dest_root, total_files, total_bytes, &msg);
                return Err(msg);
            }
        }
    }

    let start = Instant::now();
    let mut last_emit = Instant::now()
        .checked_sub(Duration::from_secs(1))
        .unwrap_or_else(Instant::now);

    let mut bytes_done = 0u64;
    let mut skipped = 0usize;
    let mut pairs: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut committed_dsts: Vec<PathBuf> = Vec::new();
    let mut created_dirs: Vec<PathBuf> = Vec::new();
    let mut fast_renamed: Vec<bool> = Vec::new();

    let emit = |cb: &mut F,
                phase: &str,
                cur_name: &str,
                files_done: usize,
                bytes_done: u64,
                skipped: usize,
                done: bool| {
        let elapsed = start.elapsed().as_secs_f64().max(0.05);
        let speed_bps = bytes_done as f64 / elapsed;
        let rem = total_bytes.saturating_sub(bytes_done);
        let eta_secs = if speed_bps > 1024.0 {
            (rem as f64 / speed_bps).round() as u64
        } else {
            0
        };
        cb(TransferProgress {
            job_title: job_title.clone(),
            phase: phase.to_string(),
            dest_dir: dest_root.clone(),
            current_file: cur_name.to_string(),
            files_done,
            files_total: total_files,
            bytes_done,
            bytes_total: total_bytes,
            skipped,
            speed_bps,
            eta_secs,
            done,
        });
    };

    let phase_label = if is_move && opts.two_phase_move {
        "Phase 1/2 · Copying & Verifying"
    } else if opts.verify_after_copy {
        "Copying & Verifying"
    } else {
        "Copying"
    };

    for (idx, item) in items.iter().enumerate() {
        let c_mode = cancel.load(AtomicOrdering::Relaxed);
        if c_mode != CANCEL_NONE {
            if c_mode == CANCEL_ROLLBACK || (is_move && opts.two_phase_move) {
                emit(&mut on_progress, "Rolling Back...", "", idx, bytes_done, skipped, false);
                let rolled = rollback_transfer_batch(&committed_dsts, &created_dirs);
                emit(&mut on_progress, "Rolled Back", "", idx, bytes_done, skipped, true);
                append_transfer_journal(
                    "ROLLED_BACK",
                    &job_title,
                    &dest_root,
                    rolled,
                    bytes_done,
                    "cancelled with rollback",
                );
                return Err(format!("Cancelled & rolled back {rolled} file(s); sources intact"));
            } else {
                emit(&mut on_progress, "Stopped (Kept)", "", idx, bytes_done, skipped, true);
                append_transfer_journal(
                    "PARTIAL",
                    &job_title,
                    &dest_root,
                    pairs.len(),
                    bytes_done,
                    "stopped and kept completed files",
                );
                return Ok(TransferOutcome {
                    pairs,
                    skipped,
                    partial_kept: true,
                });
            }
        }

        let name = item
            .src
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();

        let target = resolve_transfer_dest(&dest_root, item, org);
        if target == item.src {
            skipped += 1;
            bytes_done = bytes_done.saturating_add(item.size);
            continue;
        }

        let mut overwriting_existing = false;
        let final_dst = if target.exists() {
            match dup {
                DuplicatePolicy::SkipSameSize => {
                    let same_size = fs::metadata(&target)
                        .map(|m| m.len() == item.size)
                        .unwrap_or(false);
                    if same_size {
                        skipped += 1;
                        bytes_done = bytes_done.saturating_add(item.size);
                        if last_emit.elapsed().as_millis() >= 60 {
                            emit(&mut on_progress, phase_label, &name, idx + 1, bytes_done, skipped, false);
                            last_emit = Instant::now();
                        }
                        continue;
                    }
                    unique_dest(target)
                }
                DuplicatePolicy::Rename => unique_dest(target),
                DuplicatePolicy::Overwrite => {
                    overwriting_existing = true;
                    target
                }
            }
        } else {
            target
        };

        if let Some(parent) = final_dst.parent() {
            if let Err(e) = ensure_dir_tracked(parent, &mut created_dirs) {
                if opts.auto_rollback_on_fail || (is_move && opts.two_phase_move) {
                    let rolled = rollback_transfer_batch(&committed_dsts, &created_dirs);
                    emit(&mut on_progress, "Rolled Back", &name, idx, bytes_done, skipped, true);
                    append_transfer_journal("ROLLED_BACK", &job_title, &dest_root, rolled, bytes_done, &e);
                    return Err(format!("{e} (rolled back {rolled} file(s))"));
                }
                emit(&mut on_progress, "Failed", &name, idx, bytes_done, skipped, true);
                return Err(e);
            }
        }

        // Fast atomic same-FS rename ONLY when not using 2-phase move across a multi-file job
        // (single-file same-FS rename is already atomic).
        if is_move && (!opts.two_phase_move || total_files == 1) && fs::rename(&item.src, &final_dst).is_ok() {
            bytes_done = bytes_done.saturating_add(item.size);
            pairs.push((item.src.clone(), final_dst));
            fast_renamed.push(true);
            if last_emit.elapsed().as_millis() >= 60 {
                emit(&mut on_progress, phase_label, &name, idx + 1, bytes_done, skipped, false);
                last_emit = Instant::now();
            }
            continue;
        }

        emit(&mut on_progress, phase_label, &name, idx, bytes_done, skipped, false);
        last_emit = Instant::now();

        let res = copy_file_reliable(&item.src, &final_dst, item.size, &opts, &cancel, |chunk| {
            bytes_done = bytes_done.saturating_add(chunk);
            if last_emit.elapsed().as_millis() >= 80 {
                emit(&mut on_progress, phase_label, &name, idx, bytes_done, skipped, false);
                last_emit = Instant::now();
            }
        });

        match res {
            Ok(_) => {
                if !overwriting_existing {
                    committed_dsts.push(final_dst.clone());
                }
                pairs.push((item.src.clone(), final_dst));
                fast_renamed.push(false);
                if is_move && !opts.two_phase_move {
                    let _ = fs::remove_file(&item.src);
                }
            }
            Err(e) => {
                let c_now = cancel.load(AtomicOrdering::Relaxed);
                if c_now == CANCEL_KEEP && !(is_move && opts.two_phase_move) {
                    emit(&mut on_progress, "Stopped (Kept)", &name, idx, bytes_done, skipped, true);
                    append_transfer_journal(
                        "PARTIAL",
                        &job_title,
                        &dest_root,
                        pairs.len(),
                        bytes_done,
                        "stopped mid-file; partial kept completed",
                    );
                    return Ok(TransferOutcome {
                        pairs,
                        skipped,
                        partial_kept: true,
                    });
                }
                if opts.auto_rollback_on_fail || c_now == CANCEL_ROLLBACK || (is_move && opts.two_phase_move) {
                    emit(&mut on_progress, "Rolling Back...", &name, idx, bytes_done, skipped, false);
                    let rolled = rollback_transfer_batch(&committed_dsts, &created_dirs);
                    emit(&mut on_progress, "Rolled Back", &name, idx, bytes_done, skipped, true);
                    append_transfer_journal("ROLLED_BACK", &job_title, &dest_root, rolled, bytes_done, &e);
                    return Err(format!("{e} — rolled back {rolled} file(s); sources intact"));
                }
                emit(&mut on_progress, "Failed", &name, idx, bytes_done, skipped, true);
                append_transfer_journal("FAILED", &job_title, &dest_root, pairs.len(), bytes_done, &e);
                return Err(e);
            }
        }
    }

    // Phase 2 Commit for 2-phase Move: only remove sources AFTER 100% of copies verified!
    if is_move && opts.two_phase_move {
        emit(
            &mut on_progress,
            "Phase 2/2 · Committing Move",
            "Removing verified sources...",
            total_files,
            total_bytes,
            skipped,
            false,
        );
        for ((src, _dst), was_renamed) in pairs.iter().zip(fast_renamed.iter()) {
            if !*was_renamed {
                if let Err(e) = fs::remove_file(src) {
                    append_transfer_journal(
                        "WARN",
                        &job_title,
                        &dest_root,
                        pairs.len(),
                        total_bytes,
                        &format!("could not delete source {}: {e}", src.display()),
                    );
                }
            }
        }
    }

    emit(&mut on_progress, "Committed", "Completed", total_files, total_bytes, skipped, true);
    append_transfer_journal("COMMITTED", &job_title, &dest_root, pairs.len(), total_bytes, "");
    Ok(TransferOutcome {
        pairs,
        skipped,
        partial_kept: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_scan_rotates_between_top_level_folders() {
        let mut queue = DiskScanQueue::new(["large", "small"].into_iter().map(PathBuf::from));
        assert_eq!(queue.pop(), Some((0, PathBuf::from("large"), 0)));
        queue.push(0, vec![(PathBuf::from("large/one"), 1), (PathBuf::from("large/two"), 1)]);
        assert_eq!(queue.pop(), Some((1, PathBuf::from("small"), 0)));
        queue.push(1, vec![(PathBuf::from("small/one"), 1)]);
        assert_eq!(queue.pop(), Some((0, PathBuf::from("large/two"), 1)));
        assert_eq!(queue.pop(), Some((1, PathBuf::from("small/one"), 1)));
        assert_eq!(queue.pop(), Some((0, PathBuf::from("large/one"), 1)));
        assert_eq!(queue.pop(), None);
    }

    #[test]
    fn disk_scan_reports_exact_nested_totals_without_following_symlinks() {
        let root = std::env::temp_dir().join(format!("arkfm_disk_scan_{}", std::process::id()));
        let folder = root.join("folder");
        fs::create_dir_all(folder.join("nested")).unwrap();
        fs::write(root.join("at-root"), b"a").unwrap();
        fs::write(folder.join("first"), b"abc").unwrap();
        fs::write(folder.join("nested/second"), b"abcd").unwrap();
        std::os::unix::fs::symlink(folder.join("first"), folder.join("alias")).unwrap();

        let mut result = None;
        scan_disk_usage_stream(&root, Arc::new(AtomicBool::new(false)), |entries, total, done| {
            if done {
                result = Some((entries, total));
            }
        });
        fs::remove_dir_all(&root).unwrap();

        let (entries, total) = result.expect("completed scan");
        assert_eq!(total, 8);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, "folder");
        assert_eq!(entries[0].file_count, 2);
        assert_eq!(entries[0].size, 7);
    }

    #[test]
    fn parses_lsblk_pairs_with_spaces_and_empties() {
        let line = r#"NAME="sdb1" PKNAME="sdb" PATH="/dev/sdb1" LABEL="MY USB" SIZE="32000000000" RM="1" HOTPLUG="1" MOUNTPOINT="/run/media/ravi/MY USB" FSTYPE="exfat" TRAN="" MODEL="""#;
        let map = parse_lsblk_pairs(line);
        assert_eq!(map.get("NAME").map(String::as_str), Some("sdb1"));
        assert_eq!(map.get("LABEL").map(String::as_str), Some("MY USB"));
        assert_eq!(
            map.get("MOUNTPOINT").map(String::as_str),
            Some("/run/media/ravi/MY USB")
        );
        assert_eq!(map.get("TRAN").map(String::as_str), Some(""));
    }

    #[test]
    fn filters_photos_and_videos() {
        assert!(TransferFilter::PhotosOnly.matches(Path::new("IMG_001.JPG")));
        assert!(TransferFilter::PhotosOnly.matches(Path::new("shot.CR2")));
        assert!(!TransferFilter::PhotosOnly.matches(Path::new("clip.mp4")));
        assert!(TransferFilter::PhotosAndVideos.matches(Path::new("clip.mp4")));
        assert!(!TransferFilter::PhotosAndVideos.matches(Path::new("notes.txt")));
        assert!(TransferFilter::AllFiles.matches(Path::new("notes.txt")));
    }

    #[test]
    fn transfer_job_copies_and_skips_identical() {
        let tmp = std::env::temp_dir().join(format!("arkfm_xfer_test_{}", std::process::id()));
        let src_dir = tmp.join("src");
        let dst_dir = tmp.join("dst");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&src_dir).unwrap();
        let img = src_dir.join("photo.jpg");
        let doc = src_dir.join("readme.txt");
        fs::write(&img, b"fake-jpeg-bytes").unwrap();
        fs::write(&doc, b"ignored-in-media-mode").unwrap();

        let scan = scan_transfer_sources(&[src_dir.clone()], TransferFilter::PhotosAndVideos);
        assert_eq!(scan.photo_count, 1);
        assert_eq!(scan.video_count, 0);
        assert_eq!(scan.items.len(), 1);

        let cancel = Arc::new(AtomicU8::new(CANCEL_NONE));
        let opts = TransferConfig::default();
        let out = run_transfer_job(
            "test".into(),
            scan.items.clone(),
            dst_dir.clone(),
            TransferOrg::Flat,
            false,
            DuplicatePolicy::SkipSameSize,
            opts.clone(),
            cancel.clone(),
            |_| {},
        )
        .unwrap();
        assert_eq!(out.pairs.len(), 1);
        assert_eq!(out.skipped, 0);
        assert_eq!(fs::read(dst_dir.join("photo.jpg")).unwrap(), b"fake-jpeg-bytes");

        // Second run should skip identical file
        let out2 = run_transfer_job(
            "test2".into(),
            scan.items,
            dst_dir.clone(),
            TransferOrg::Flat,
            false,
            DuplicatePolicy::SkipSameSize,
            opts,
            cancel,
            |_| {},
        )
        .unwrap();
        assert_eq!(out2.pairs.len(), 0);
        assert_eq!(out2.skipped, 1);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn two_phase_move_rolls_back_cleanly_on_error() {
        let tmp = std::env::temp_dir().join(format!("arkfm_rollback_test_{}", std::process::id()));
        let src_dir = tmp.join("src");
        let dst_dir = tmp.join("dst");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&src_dir).unwrap();
        fs::create_dir_all(&dst_dir).unwrap();

        let good_file = src_dir.join("a.jpg");
        fs::write(&good_file, b"valid-photo-data").unwrap();

        let missing_file = src_dir.join("missing.jpg");
        let items = vec![
            TransferItem {
                src: good_file.clone(),
                rel: PathBuf::from("a.jpg"),
                size: 16,
                modified: None,
            },
            TransferItem {
                src: missing_file,
                rel: PathBuf::from("missing.jpg"),
                size: 10,
                modified: None,
            },
        ];

        let cancel = Arc::new(AtomicU8::new(CANCEL_NONE));
        let mut opts = TransferConfig::default();
        opts.retry_count = 0;

        let res = run_transfer_job(
            "move-rollback".into(),
            items,
            dst_dir.clone(),
            TransferOrg::Flat,
            true,
            DuplicatePolicy::Rename,
            opts,
            cancel,
            |_| {},
        );
        assert!(res.is_err());
        // Source file MUST remain untouched because Phase 1 failed before Phase 2 commit
        assert!(good_file.exists());
        // Destination file committed in Phase 1 MUST be rolled back
        assert!(!dst_dir.join("a.jpg").exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn parses_gio_mtp_phone_volume() {
        let sample = r#"
Drive(1): WD Blue SN5000 500GB
  Type: GProxyDrive (GProxyVolumeMonitorUDisks2)
  Volume(0): CPH2603
    Type: GProxyVolume (GProxyVolumeMonitorMTP)
    ids:
     unix-device: '/dev/bus/usb/003/011'
    activation_root=mtp://OPPO_CPH2603_55MNXCRO9P7PINXS/
    can_mount=1
"#;
        let devs = parse_gio_mtp_volumes(sample, Path::new("/nonexistent_gvfs"));
        assert_eq!(devs.len(), 1);
        assert!(devs[0].is_mtp);
        assert_eq!(devs[0].display_name(), "CPH2603");
        assert_eq!(
            devs[0].uri.as_deref(),
            Some("mtp://OPPO_CPH2603_55MNXCRO9P7PINXS/")
        );
        assert_eq!(
            devs[0].unix_device.as_deref(),
            Some(Path::new("/dev/bus/usb/003/011"))
        );
    }
}
