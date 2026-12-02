use crate::config::{Config, ImagePreviewMode, SortBy, KEYBIND_META};
use crate::fs_ops::{
    self, copy_paths, create_dir_safe, delete_permanent, disk_usage, empty_trash, extract_archive,
    fuzzy_find, git_status, is_image_file, is_video_file, move_paths, open_image, open_terminal,
    open_xdg, pacman_owner, read_dir_sorted, toggle_executable, trash_paths, Entry,
};
use crate::media::{decode_image_halfblocks, encode_png_bytes, is_kitty, HalfBlockRows, VideoSession};
use crate::preview::{load_preview, PreviewContent};
use crate::theme::{Theme, ThemePreset};
use ratatui::layout::Rect;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipOp {
    Copy,
    Cut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    Appearance,
    Behavior,
    Media,
    Sorting,
    Keybindings,
}

impl SettingsTab {
    pub const ALL: [SettingsTab; 5] = [
        SettingsTab::Appearance,
        SettingsTab::Behavior,
        SettingsTab::Media,
        SettingsTab::Sorting,
        SettingsTab::Keybindings,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SettingsTab::Appearance => "Appearance",
            SettingsTab::Behavior => "Behavior",
            SettingsTab::Media => "Media",
            SettingsTab::Sorting => "Sorting",
            SettingsTab::Keybindings => "Keybindings",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptKind {
    NewFile,
    NewDir,
    Rename(PathBuf),
    EditorCmd,
    Filter,
    FuzzySearch,
    CommandPalette,
}

#[derive(Debug, Clone)]
pub enum Modal {
    ConfirmDelete {
        paths: Vec<PathBuf>,
        permanent: bool,
    },
    Prompt {
        kind: PromptKind,
        title: String,
        input: String,
    },
    ArchMenu {
        cursor: usize,
    },
    Settings {
        tab: SettingsTab,
        cursor: usize,
        rebinding: bool,
    },
    Help {
        query: String,
        scroll: usize,
    },
    FuzzyResults {
        query: String,
        results: Vec<PathBuf>,
        cursor: usize,
    },
    DiskUsage {
        root: PathBuf,
        items: Vec<crate::fs_ops::DiskEntry>,
        total_size: u64,
        cursor: usize,
        scanning: bool,
    },
    TrashBin {
        items: Vec<crate::fs_ops::TrashItem>,
        cursor: usize,
    },
    ImageViewer {
        path: PathBuf,
        dims: String,
        dims_px: (u32, u32),
        rows: HalfBlockRows,
        png: Option<Vec<u8>>,
        zoom: u8,
        slideshow: bool,
        last_slide: Instant,
    },
    VideoPlayer {
        title: String,
        rows: HalfBlockRows,
        position: f64,
        duration: f64,
        paused: bool,
        muted: bool,
        loop_play: bool,
    },
}

#[derive(Debug, Clone)]
pub enum UndoOp {
    Rename { from: PathBuf, to: PathBuf },
    Created { paths: Vec<PathBuf> },
    Moved { pairs: Vec<(PathBuf, PathBuf)> },   // (src, dst)
    Trashed { pairs: Vec<(PathBuf, PathBuf)> }, // (orig, trashed)
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub message: String,
    pub is_error: bool,
    pub expires: Instant,
}

#[derive(Debug, Clone)]
pub enum ExternalCmd {
    Editor { editor: String, file: PathBuf },
    SudoEdit { file: PathBuf },
}

pub enum BgEvent {
    DirLoaded {
        req_id: u64,
        cwd: PathBuf,
        entries: Result<Vec<Entry>, String>,
        left_entries: Vec<Entry>,
        git: Option<(String, bool)>,
        disk: Option<(u64, u64)>,
    },
    PreviewLoaded {
        req_id: u64,
        content: PreviewContent,
    },
    FuzzyResults {
        query: String,
        results: Vec<PathBuf>,
    },
    DiskUsageReady {
        root: PathBuf,
        items: Vec<crate::fs_ops::DiskEntry>,
        total_size: u64,
        done: bool,
    },
    PushUndo(UndoOp),
    ToastMsg {
        message: String,
        is_error: bool,
    },
    VideoFrame {
        rows: HalfBlockRows,
        position: f64,
    },
    ImageCached {
        path: PathBuf,
        dims_px: (u32, u32),
        png: Vec<u8>,
    },
    RefreshNeeded,
}

#[derive(Default, Clone)]
pub struct Hitboxes {
    pub left_area: Rect,
    pub center_area: Rect,
    pub right_area: Rect,
    pub breadcrumbs: Vec<(Rect, PathBuf)>,
    pub footer_actions: Vec<(Rect, &'static str)>,
}

pub struct App {
    pub config: Config,
    pub cwd: PathBuf,
    pub prev_dir: Option<PathBuf>,
    pub left_entries: Vec<Entry>,
    pub left_show_bookmarks: bool,
    pub bookmarks: Vec<(String, PathBuf)>,
    pub entries: Vec<Entry>,
    pub filtered: Vec<usize>,
    pub filter_query: String,
    pub cursor: usize,
    pub scroll: usize,
    pub preview_scroll: usize,
    pub focused: Pane,
    pub selected: HashSet<PathBuf>,
    pub visual_anchor: Option<usize>,
    pub clipboard: Option<(ClipOp, Vec<PathBuf>)>,
    pub preview: PreviewContent,
    pub git_info: Option<(String, bool)>,
    pub disk_info: Option<(u64, u64)>,
    pub modal: Option<Modal>,
    pub toasts: Vec<Toast>,
    pub undo_stack: Vec<UndoOp>,
    pub pending_key: Option<char>,
    pub should_quit: bool,
    pub pending_external: Option<ExternalCmd>,
    pub last_click: Option<(Instant, usize, Pane)>,
    pub hitboxes: Hitboxes,
    pub dir_req_id: u64,
    pub prev_req_id: u64,
    pub term_size: (u16, u16),
    pub kitty_target: Option<(PathBuf, Vec<u8>, Rect)>,
    pub image_cache: HashMap<PathBuf, ((u32, u32), Vec<u8>)>,
    pub disk_cache: HashMap<PathBuf, (Vec<crate::fs_ops::DiskEntry>, u64)>,
    pub disk_scan_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub video_session: Option<VideoSession>,
    pub tx: Sender<BgEvent>,
}

impl App {
    pub fn new(start_dir: PathBuf, tx: Sender<BgEvent>) -> Self {
        let config = Config::load();
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        let bookmarks = vec![
            ("Home".into(), home.clone()),
            ("Desktop".into(), home.join("Desktop")),
            ("Documents".into(), home.join("Documents")),
            ("Downloads".into(), home.join("Downloads")),
            ("Music".into(), home.join("Music")),
            ("Pictures".into(), home.join("Pictures")),
            ("Videos".into(), home.join("Videos")),
            ("/etc".into(), PathBuf::from("/etc")),
            ("/mnt".into(), PathBuf::from("/mnt")),
        ];

        let mut app = Self {
            config,
            cwd: start_dir,
            prev_dir: None,
            left_entries: Vec::new(),
            left_show_bookmarks: true,
            bookmarks,
            entries: Vec::new(),
            filtered: Vec::new(),
            filter_query: String::new(),
            cursor: 0,
            scroll: 0,
            preview_scroll: 0,
            focused: Pane::Center,
            selected: HashSet::new(),
            visual_anchor: None,
            clipboard: None,
            preview: PreviewContent::Empty("Loading...".to_string()),
            git_info: None,
            disk_info: None,
            modal: None,
            toasts: Vec::new(),
            undo_stack: Vec::new(),
            pending_key: None,
            should_quit: false,
            pending_external: None,
            last_click: None,
            hitboxes: Hitboxes::default(),
            dir_req_id: 0,
            prev_req_id: 0,
            term_size: (120, 40),
            kitty_target: None,
            image_cache: HashMap::new(),
            disk_cache: HashMap::new(),
            disk_scan_cancel: None,
            video_session: None,
            tx,
        };
        app.reload_dir();
        app
    }

    pub fn theme(&self) -> Theme {
        Theme::from_preset(self.config.appearance.theme)
    }

    pub fn toast(&mut self, msg: impl Into<String>, is_error: bool) {
        self.toasts.push(Toast {
            message: msg.into(),
            is_error,
            expires: Instant::now() + Duration::from_secs(if is_error { 5 } else { 3 }),
        });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    pub fn prune_toasts(&mut self) {
        let now = Instant::now();
        self.toasts.retain(|t| t.expires > now);
    }

    /// Format a human-friendly description of one or more target paths for toast messages.
    pub fn describe_targets(paths: &[PathBuf]) -> String {
        if paths.len() == 1 {
            let p = &paths[0];
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.display().to_string());
            if p.is_dir() {
                format!("folder \"{name}\"")
            } else if is_image_file(p) {
                format!("image \"{name}\"")
            } else if is_video_file(p) {
                format!("video \"{name}\"")
            } else {
                format!("\"{name}\"")
            }
        } else {
            format!("{} items", paths.len())
        }
    }

    pub fn copy_to_clipboard(&mut self) {
        let t = self.active_targets();
        if t.is_empty() {
            self.toast("Nothing selected to copy", true);
            return;
        }
        let desc = Self::describe_targets(&t);
        fs_ops::copy_to_system_clipboard(&t);
        self.clipboard = Some((ClipOp::Copy, t));
        self.toast(format!("Copied {desc} to clipboard"), false);
    }

    pub fn cut_to_clipboard(&mut self) {
        let t = self.active_targets();
        if t.is_empty() {
            self.toast("Nothing selected to cut", true);
            return;
        }
        let desc = Self::describe_targets(&t);
        self.clipboard = Some((ClipOp::Cut, t));
        self.toast(format!("Cut {desc} to clipboard"), false);
    }

    pub fn reload_dir(&mut self) {
        self.dir_req_id += 1;
        let req_id = self.dir_req_id;
        let cwd = self.cwd.clone();
        let show_hidden = self.config.appearance.show_hidden;
        let sort = self.config.sorting.clone();
        let tx = self.tx.clone();

        thread::spawn(move || {
            let entries = read_dir_sorted(&cwd, show_hidden, &sort);
            let left_entries = cwd
                .parent()
                .and_then(|p| read_dir_sorted(p, show_hidden, &sort).ok())
                .unwrap_or_default();
            let git = git_status(&cwd);
            let disk = disk_usage(&cwd);
            let _ = tx.send(BgEvent::DirLoaded {
                req_id,
                cwd,
                entries,
                left_entries,
                git,
                disk,
            });
        });
    }

    pub fn apply_filter(&mut self) {
        let q = self.filter_query.to_lowercase();
        self.filtered = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| q.is_empty() || e.name.to_lowercase().contains(&q))
            .map(|(i, _)| i)
            .collect();
        if self.filtered.is_empty() {
            self.cursor = 0;
        } else if self.cursor >= self.filtered.len() {
            self.cursor = self.filtered.len() - 1;
        }
        self.request_preview();
    }

    pub fn current_entry(&self) -> Option<&Entry> {
        let idx = *self.filtered.get(self.cursor)?;
        self.entries.get(idx)
    }

    pub fn request_preview(&mut self) {
        self.prev_req_id += 1;
        let req_id = self.prev_req_id;
        self.preview_scroll = 0;
        let Some(entry) = self.current_entry() else {
            self.preview = PreviewContent::Empty("(empty directory)".to_string());
            return;
        };
        let path = entry.path.clone();
        if is_image_file(&path) && self.config.behavior.image_preview == crate::config::ImagePreviewMode::Chafa {
            if let Some((dims_px, png)) = self.image_cache.get(&path) {
                let title = entry.name.clone();
                let meta = vec![
                    format!("Dims: {}x{}   Size: {}", dims_px.0, dims_px.1, entry.formatted_size().trim()),
                    "Enter / Double-click: open inbuilt Image Viewer".to_string(),
                ];
                self.preview = PreviewContent::Image {
                    title,
                    meta,
                    rows: Vec::new(),
                    png: Some(png.clone()),
                    dims_px: *dims_px,
                };
                self.prefetch_adjacent_images(&path);
                return;
            }
        }
        let show_hidden = self.config.appearance.show_hidden;
        let sort = self.config.sorting.clone();
        let img_mode = self.config.behavior.image_preview;
        let theme = self.theme();
        let tx = self.tx.clone();

        thread::spawn(move || {
            let content = load_preview(&path, show_hidden, &sort, img_mode, &theme);
            let _ = tx.send(BgEvent::PreviewLoaded { req_id, content });
        });
    }

    pub fn handle_bg_event(&mut self, ev: BgEvent) {
        match ev {
            BgEvent::DirLoaded {
                req_id,
                cwd,
                entries,
                left_entries,
                git,
                disk,
            } => {
                if req_id != self.dir_req_id || cwd != self.cwd {
                    return;
                }
                match entries {
                    Ok(list) => {
                        self.entries = list;
                        self.left_entries = left_entries;
                        self.git_info = git;
                        self.disk_info = disk;
                        self.selected.clear();
                        self.visual_anchor = None;
                        self.apply_filter();
                    }
                    Err(err) => self.toast(err, true),
                }
            }
            BgEvent::PreviewLoaded { req_id, content } => {
                if req_id == self.prev_req_id {
                    if let PreviewContent::Image { png: Some(ref bytes), dims_px, .. } = content {
                        if let Some(cur_path) = self.current_entry().map(|e| e.path.clone()) {
                            if self.image_cache.len() >= 24 {
                                self.image_cache.clear();
                            }
                            self.image_cache.insert(cur_path.clone(), (dims_px, bytes.clone()));
                            self.prefetch_adjacent_images(&cur_path);
                        }
                    }
                    self.preview = content;
                }
            }
            BgEvent::FuzzyResults { query, results } => {
                self.modal = Some(Modal::FuzzyResults {
                    query,
                    results,
                    cursor: 0,
                });
            }
            BgEvent::DiskUsageReady {
                root,
                items,
                total_size,
                done,
            } => {
                if done {
                    self.disk_cache.insert(root.clone(), (items.clone(), total_size));
                }
                if let Some(Modal::DiskUsage {
                    root: cur_root,
                    cursor,
                    ..
                }) = &self.modal
                {
                    if *cur_root == root {
                        let clamped = if items.is_empty() {
                            0
                        } else {
                            (*cursor).min(items.len() - 1)
                        };
                        self.modal = Some(Modal::DiskUsage {
                            root,
                            items,
                            total_size,
                            cursor: clamped,
                            scanning: !done,
                        });
                    }
                }
            }
            BgEvent::ToastMsg { message, is_error } => self.toast(message, is_error),
            BgEvent::VideoFrame { rows, position } => {
                if let Some(Modal::VideoPlayer {
                    title,
                    duration,
                    paused,
                    muted,
                    loop_play,
                    ..
                }) = self.modal.take()
                {
                    if let Some(vs) = self.video_session.as_mut() {
                        vs.position = position;
                    }
                    self.modal = Some(Modal::VideoPlayer {
                        title,
                        rows,
                        position,
                        duration,
                        paused,
                        muted,
                        loop_play,
                    });
                }
            }
            BgEvent::ImageCached { path, dims_px, png } => {
                if self.image_cache.len() >= 24 {
                    self.image_cache.clear();
                }
                self.image_cache.insert(path, (dims_px, png));
            }
            BgEvent::PushUndo(op) => self.push_undo(op),
            BgEvent::RefreshNeeded => {
                self.disk_cache.clear();
                self.reload_dir();
                if let Some(Modal::DiskUsage { root, .. }) = &self.modal {
                    let r = root.clone();
                    self.open_disk_usage(r, true);
                }
            }
        }
    }

    pub fn change_dir(&mut self, target: PathBuf) {
        if !target.is_dir() {
            self.toast(format!("Not a directory: {}", target.display()), true);
            return;
        }
        if let Err(e) = fs::read_dir(&target) {
            self.toast(format!("Cannot open {}: {e}", target.display()), true);
            return;
        }
        self.prev_dir = Some(self.cwd.clone());
        self.cwd = target;
        self.cursor = 0;
        self.scroll = 0;
        self.filter_query.clear();
        self.reload_dir();
    }

    pub fn go_parent(&mut self) {
        if let Some(parent) = self.cwd.parent().map(Path::to_path_buf) {
            let prev_name = self.cwd.file_name().map(|n| n.to_string_lossy().into_owned());
            self.change_dir(parent);
            if let Some(name) = prev_name {
                if let Some(pos) = self.entries.iter().position(|e| e.name == name) {
                    self.cursor = pos;
                }
            }
        }
    }

    pub fn move_cursor(&mut self, delta: isize) {
        if self.filtered.is_empty() {
            return;
        }
        let max = self.filtered.len() as isize - 1;
        let next = (self.cursor as isize + delta).clamp(0, max) as usize;
        if next != self.cursor {
            self.cursor = next;
            if let Some(anchor) = self.visual_anchor {
                self.select_visual_range(anchor, self.cursor);
            }
            self.request_preview();
        }
    }

    pub fn select_visual_range(&mut self, a: usize, b: usize) {
        self.selected.clear();
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        for vis_i in lo..=hi {
            if let Some(&idx) = self.filtered.get(vis_i) {
                if let Some(e) = self.entries.get(idx) {
                    self.selected.insert(e.path.clone());
                }
            }
        }
    }

    pub fn toggle_current_selection(&mut self) {
        let Some(p) = self.current_entry().map(|e| e.path.clone()) else {
            return;
        };
        if !self.selected.remove(&p) {
            self.selected.insert(p);
        }
        self.move_cursor(1);
    }

    pub fn select_all(&mut self) {
        if self.selected.len() == self.filtered.len() {
            self.selected.clear();
        } else {
            for &idx in &self.filtered {
                if let Some(e) = self.entries.get(idx) {
                    self.selected.insert(e.path.clone());
                }
            }
        }
    }

    pub fn active_targets(&self) -> Vec<PathBuf> {
        if !self.selected.is_empty() {
            self.selected.iter().cloned().collect()
        } else if let Some(e) = self.current_entry() {
            vec![e.path.clone()]
        } else {
            Vec::new()
        }
    }

    pub fn open_current(&mut self) {
        let Some(entry) = self.current_entry().cloned() else {
            return;
        };
        if entry.is_dir {
            self.change_dir(entry.path);
            return;
        }
        if is_image_file(&entry.path) {
            self.open_inbuilt_image(entry.path, false);
            return;
        }
        if is_video_file(&entry.path) {
            self.open_inbuilt_video(entry.path);
            return;
        }
        let is_web = entry
            .path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "html" | "htm" | "xhtml" | "mhtml"));
        if is_web {
            match open_xdg(&entry.path) {
                Ok(_) => self.toast(format!("Opening \"{}\" in browser", entry.name), false),
                Err(e) => self.toast(e, true),
            }
            return;
        }
        if fs_ops::is_text_like(&entry.path) {
            self.pending_external = Some(ExternalCmd::Editor {
                editor: self.config.behavior.editor.clone(),
                file: entry.path,
            });
        } else if let Err(e) = open_xdg(&entry.path) {
            self.toast(e, true);
        }
    }

    pub fn open_inbuilt_image(&mut self, path: PathBuf, slideshow: bool) {
        let max_cols = self.term_size.0.saturating_sub(8).max(20) as u32;
        let max_rows = self.term_size.1.saturating_sub(7).max(10) as u32;

        let (dims_px, png) = if let Some((d, cached)) = self.image_cache.get(&path) {
            (*d, Some(cached.clone()))
        } else if is_kitty() {
            let d = crate::media::probe_dimensions(&path).unwrap_or((1, 1));
            let p = encode_png_bytes(&path, 960, 720);
            if let Some(ref bytes) = p {
                if self.image_cache.len() >= 24 {
                    self.image_cache.clear();
                }
                self.image_cache.insert(path.clone(), (d, bytes.clone()));
            }
            (d, p)
        } else {
            (crate::media::probe_dimensions(&path).unwrap_or((1, 1)), None)
        };

        let dims = if dims_px.0 > 1 {
            format!("{}x{}", dims_px.0, dims_px.1)
        } else {
            "unknown".to_string()
        };
        let rows = if png.is_none() {
            decode_image_halfblocks(&path, max_cols, max_rows).unwrap_or_default()
        } else {
            Vec::new()
        };
        if png.is_some() || !rows.is_empty() {
            self.prefetch_adjacent_images(&path);
            self.modal = Some(Modal::ImageViewer {
                path,
                dims,
                dims_px,
                rows,
                png,
                zoom: 1,
                slideshow,
                last_slide: Instant::now(),
            });
        } else if let Err(e) = open_image(
            &path,
            &self.config.media.image_viewer,
            self.config.media.slideshow_seconds,
            slideshow,
        ) {
            self.toast(e, true);
        }
    }

    fn prefetch_adjacent_images(&self, current: &Path) {
        if !is_kitty() {
            return;
        }
        let images: Vec<PathBuf> = self
            .filtered
            .iter()
            .filter_map(|&i| self.entries.get(i))
            .filter(|e| is_image_file(&e.path))
            .map(|e| e.path.clone())
            .collect();
        if images.len() <= 1 {
            return;
        }
        let pos = images.iter().position(|p| p == current).unwrap_or(0);
        let mut to_fetch = Vec::new();
        for offset in [1isize, 2, -1] {
            let idx = ((pos as isize + offset).rem_euclid(images.len() as isize)) as usize;
            let cand = &images[idx];
            if !self.image_cache.contains_key(cand) && !to_fetch.contains(cand) {
                to_fetch.push(cand.clone());
            }
        }
        if to_fetch.is_empty() {
            return;
        }
        let tx = self.tx.clone();
        thread::spawn(move || {
            for p in to_fetch {
                let d = crate::media::probe_dimensions(&p).unwrap_or((1, 1));
                if let Some(png) = encode_png_bytes(&p, 960, 720) {
                    let _ = tx.send(BgEvent::ImageCached { path: p, dims_px: d, png });
                }
            }
        });
    }

    pub fn step_image_viewer(&mut self, delta: isize) {
        let images: Vec<PathBuf> = self
            .filtered
            .iter()
            .filter_map(|&i| self.entries.get(i))
            .filter(|e| is_image_file(&e.path))
            .map(|e| e.path.clone())
            .collect();
        if images.is_empty() {
            return;
        }
        let (cur_path, zoom, slideshow) = match &self.modal {
            Some(Modal::ImageViewer { path, zoom, slideshow, .. }) => (path.clone(), *zoom, *slideshow),
            _ => return,
        };
        let pos = images.iter().position(|p| *p == cur_path).unwrap_or(0) as isize;
        let next = ((pos + delta).rem_euclid(images.len() as isize)) as usize;
        self.open_inbuilt_image(images[next].clone(), slideshow);
        if let Some(Modal::ImageViewer { zoom: z, .. }) = self.modal.as_mut() {
            *z = zoom;
        }
    }

    pub fn tick_slideshow(&mut self) {
        let secs = self.config.media.slideshow_seconds.max(1);
        let due = matches!(
            &self.modal,
            Some(Modal::ImageViewer { slideshow: true, last_slide, .. })
                if last_slide.elapsed() >= Duration::from_secs(secs)
        );
        if due {
            self.step_image_viewer(1);
        }
    }

    pub fn open_inbuilt_video(&mut self, path: PathBuf) {
        self.close_video();
        let m = &self.config.media;
        let cols = self.term_size.0.saturating_sub(6).max(24) as u32;
        let rows = self.term_size.1.saturating_sub(6).max(12) as u32;
        let title = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Video".to_string());
        let sess = VideoSession::start(
            path,
            cols,
            rows,
            m.mpv_loop,
            m.mpv_mute,
            m.mpv_hwdec,
            0.0,
            self.tx.clone(),
        );
        let duration = sess.duration;
        let muted = sess.muted;
        let loop_play = sess.loop_play;
        self.video_session = Some(sess);
        self.modal = Some(Modal::VideoPlayer {
            title,
            rows: Vec::new(),
            position: 0.0,
            duration,
            paused: false,
            muted,
            loop_play,
        });
    }

    pub fn video_toggle_pause(&mut self) {
        let tx = self.tx.clone();
        if let Some(vs) = self.video_session.as_mut() {
            vs.paused = !vs.paused;
            if vs.paused {
                vs.stop_streams();
            } else {
                let p = vs.position;
                vs.spawn_streams(p, tx);
            }
            if let Some(Modal::VideoPlayer { paused, .. }) = self.modal.as_mut() {
                *paused = vs.paused;
            }
        }
    }

    pub fn video_seek(&mut self, delta: f64) {
        let tx = self.tx.clone();
        if let Some(vs) = self.video_session.as_mut() {
            let max_d = if vs.duration > 0.0 { vs.duration } else { f64::MAX };
            let target = (vs.position + delta).clamp(0.0, max_d);
            vs.position = target;
            if !vs.paused {
                vs.spawn_streams(target, tx);
            }
            if let Some(Modal::VideoPlayer { position, .. }) = self.modal.as_mut() {
                *position = target;
            }
        }
    }

    pub fn video_toggle_mute(&mut self) {
        let tx = self.tx.clone();
        if let Some(vs) = self.video_session.as_mut() {
            vs.muted = !vs.muted;
            let p = vs.position;
            if !vs.paused {
                vs.spawn_streams(p, tx);
            }
            if let Some(Modal::VideoPlayer { muted, .. }) = self.modal.as_mut() {
                *muted = vs.muted;
            }
        }
    }

    pub fn video_toggle_loop(&mut self) {
        let tx = self.tx.clone();
        if let Some(vs) = self.video_session.as_mut() {
            vs.loop_play = !vs.loop_play;
            let p = vs.position;
            if !vs.paused {
                vs.spawn_streams(p, tx);
            }
            if let Some(Modal::VideoPlayer { loop_play, .. }) = self.modal.as_mut() {
                *loop_play = vs.loop_play;
            }
        }
    }

    pub fn close_video(&mut self) {
        if let Some(mut vs) = self.video_session.take() {
            vs.stop_streams();
        }
    }

    pub fn push_undo(&mut self, op: UndoOp) {
        self.undo_stack.push(op);
        if self.undo_stack.len() > 30 {
            self.undo_stack.remove(0);
        }
    }

    pub fn undo_last(&mut self) {
        let Some(op) = self.undo_stack.pop() else {
            self.toast("Nothing to undo", false);
            return;
        };
        let tx = self.tx.clone();
        thread::spawn(move || {
            let res: Result<String, String> = match op {
                UndoOp::Rename { from, to } => fs_ops::move_exact(&from, &to).map(|_| {
                    let name = to.file_name().unwrap_or_default().to_string_lossy();
                    format!("Undid rename -> \"{name}\"")
                }),
                UndoOp::Created { paths } => {
                    let desc = Self::describe_targets(&paths);
                    trash_paths(&paths).map(|_| format!("Undid create/copy (trashed {desc})"))
                }
                UndoOp::Moved { pairs } => {
                    let mut last_err = None;
                    let mut n = 0usize;
                    for (src, dst) in pairs {
                        if let Err(e) = fs_ops::move_exact(&dst, &src) {
                            last_err = Some(e);
                        } else {
                            n += 1;
                        }
                    }
                    if let Some(e) = last_err {
                        Err(e)
                    } else {
                        Ok(format!("Undid move ({n} item(s))"))
                    }
                }
                UndoOp::Trashed { pairs } => {
                    let mut last_err = None;
                    let mut n = 0usize;
                    for (orig, trashed) in pairs {
                        if let Err(e) = fs_ops::restore_from_trash(&orig, &trashed) {
                            last_err = Some(e);
                        } else {
                            n += 1;
                        }
                    }
                    if let Some(e) = last_err {
                        Err(e)
                    } else {
                        Ok(format!("Restored {n} item(s) from Trash"))
                    }
                }
            };
            match res {
                Ok(msg) => {
                    let _ = tx.send(BgEvent::ToastMsg { message: msg, is_error: false });
                    let _ = tx.send(BgEvent::RefreshNeeded);
                }
                Err(e) => {
                    let _ = tx.send(BgEvent::ToastMsg { message: e, is_error: true });
                }
            }
        });
    }

    pub fn paste_clipboard(&mut self) {
        let Some((op, sources)) = self.clipboard.clone() else {
            self.toast("Clipboard is empty", false);
            return;
        };
        let desc = Self::describe_targets(&sources);
        let dest = self.cwd.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let res = match op {
                ClipOp::Copy => copy_paths(&sources, &dest),
                ClipOp::Cut => move_paths(&sources, &dest),
            };
            match res {
                Ok(pairs) => {
                    let verb = if op == ClipOp::Copy { "Pasted" } else { "Moved" };
                    let undo = if op == ClipOp::Copy {
                        UndoOp::Created {
                            paths: pairs.into_iter().map(|(_, dst)| dst).collect(),
                        }
                    } else {
                        UndoOp::Moved { pairs }
                    };
                    let _ = tx.send(BgEvent::PushUndo(undo));
                    let _ = tx.send(BgEvent::ToastMsg {
                        message: format!("{verb} {desc}"),
                        is_error: false,
                    });
                    let _ = tx.send(BgEvent::RefreshNeeded);
                }
                Err(e) => {
                    let _ = tx.send(BgEvent::ToastMsg { message: e, is_error: true });
                }
            }
        });
        if op == ClipOp::Cut {
            self.clipboard = None;
        }
    }

    pub fn trigger_delete(&mut self, permanent: bool) {
        let targets = self.active_targets();
        if targets.is_empty() {
            return;
        }
        if self.config.behavior.confirm_delete || permanent {
            self.modal = Some(Modal::ConfirmDelete {
                paths: targets,
                permanent,
            });
        } else {
            self.execute_delete(targets, !self.config.behavior.use_trash);
        }
    }

    pub fn execute_delete(&mut self, paths: Vec<PathBuf>, permanent: bool) {
        let desc = Self::describe_targets(&paths);
        let tx = self.tx.clone();
        thread::spawn(move || {
            if permanent {
                match delete_permanent(&paths) {
                    Ok(_n) => {
                        let _ = tx.send(BgEvent::ToastMsg {
                            message: format!("Deleted {desc}"),
                            is_error: false,
                        });
                        let _ = tx.send(BgEvent::RefreshNeeded);
                    }
                    Err(e) => {
                        let _ = tx.send(BgEvent::ToastMsg { message: e, is_error: true });
                    }
                }
            } else {
                match trash_paths(&paths) {
                    Ok(pairs) => {
                        let _ = tx.send(BgEvent::PushUndo(UndoOp::Trashed { pairs }));
                        let _ = tx.send(BgEvent::ToastMsg {
                            message: format!("Trashed {desc}"),
                            is_error: false,
                        });
                        let _ = tx.send(BgEvent::RefreshNeeded);
                    }
                    Err(e) => {
                        let _ = tx.send(BgEvent::ToastMsg { message: e, is_error: true });
                    }
                }
            }
        });
    }

    pub fn open_trash_bin(&mut self) {
        let items = fs_ops::list_trash();
        self.modal = Some(Modal::TrashBin { items, cursor: 0 });
    }

    pub fn restore_trash_item(&mut self, item: crate::fs_ops::TrashItem, cursor: usize) {
        match fs_ops::restore_from_trash(&item.orig_path, &item.trashed_path) {
            Ok(_) => {
                self.toast(format!("Restored \"{}\"", item.name), false);
                self.reload_dir();
                let items = fs_ops::list_trash();
                let next_c = if items.is_empty() { 0 } else { cursor.min(items.len() - 1) };
                self.modal = Some(Modal::TrashBin { items, cursor: next_c });
            }
            Err(e) => self.toast(e, true),
        }
    }

    pub fn delete_trash_item(&mut self, item: crate::fs_ops::TrashItem, cursor: usize) {
        match fs_ops::delete_from_trash(&item.trashed_path) {
            Ok(_) => {
                self.toast(format!("Permanently deleted \"{}\"", item.name), false);
                let items = fs_ops::list_trash();
                let next_c = if items.is_empty() { 0 } else { cursor.min(items.len() - 1) };
                self.modal = Some(Modal::TrashBin { items, cursor: next_c });
            }
            Err(e) => self.toast(e, true),
        }
    }

    pub fn empty_trash_bin(&mut self) {
        match empty_trash() {
            Ok(msg) => {
                self.toast(msg, false);
                self.modal = Some(Modal::TrashBin { items: Vec::new(), cursor: 0 });
            }
            Err(e) => self.toast(e, true),
        }
    }

    pub fn cancel_disk_usage(&mut self) {
        if let Some(flag) = self.disk_scan_cancel.take() {
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    pub fn open_disk_usage(&mut self, root: PathBuf, force_rescan: bool) {
        self.cancel_disk_usage();
        if !force_rescan {
            if let Some((items, total_size)) = self.disk_cache.get(&root).cloned() {
                self.modal = Some(Modal::DiskUsage {
                    root,
                    items,
                    total_size,
                    cursor: 0,
                    scanning: false,
                });
                return;
            }
        }
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.disk_scan_cancel = Some(std::sync::Arc::clone(&cancel));
        self.modal = Some(Modal::DiskUsage {
            root: root.clone(),
            items: Vec::new(),
            total_size: 0,
            cursor: 0,
            scanning: true,
        });
        let tx = self.tx.clone();
        thread::spawn(move || {
            fs_ops::scan_disk_usage_stream(&root, cancel, |items, total_size, done| {
                let _ = tx.send(BgEvent::DiskUsageReady {
                    root: root.clone(),
                    items,
                    total_size,
                    done,
                });
            });
        });
    }

    pub fn run_arch_action(&mut self, idx: usize) {
        let cur = self.current_entry().cloned();
        let cwd = self.cwd.clone();
        let tx = self.tx.clone();
        self.modal = None;
        match idx {
            0 => {
                let Some(e) = cur else { return };
                thread::spawn(move || match extract_archive(&e.path, &cwd) {
                    Ok(msg) => {
                        let _ = tx.send(BgEvent::ToastMsg { message: msg, is_error: false });
                        let _ = tx.send(BgEvent::RefreshNeeded);
                    }
                    Err(err) => {
                        let _ = tx.send(BgEvent::ToastMsg { message: err, is_error: true });
                    }
                });
            }
            1 => {
                match open_terminal(&cwd) {
                    Ok(_) => self.toast(format!("Opened terminal in {}", cwd.display()), false),
                    Err(e) => self.toast(e, true),
                }
            }
            2 => {
                let Some(e) = cur else { return };
                thread::spawn(move || match pacman_owner(&e.path) {
                    Ok(msg) => {
                        let _ = tx.send(BgEvent::ToastMsg { message: msg, is_error: false });
                    }
                    Err(err) => {
                        let _ = tx.send(BgEvent::ToastMsg { message: err, is_error: true });
                    }
                });
            }
            3 => {
                let Some(e) = cur else { return };
                match toggle_executable(&e.path) {
                    Ok(exec) => {
                        self.toast(
                            format!("{} executable: {}", e.name, if exec { "ON" } else { "OFF" }),
                            false,
                        );
                        self.reload_dir();
                    }
                    Err(err) => self.toast(err, true),
                }
            }
            4 => {
                if let Some(e) = cur {
                    if !e.is_dir {
                        self.pending_external = Some(ExternalCmd::SudoEdit { file: e.path });
                    } else {
                        self.toast("Select a file to sudoedit", true);
                    }
                }
            }
            5 => {
                // Start image slideshow on current folder or file
                let target = cur.map(|e| e.path).unwrap_or(cwd);
                if target.is_file() && is_image_file(&target) {
                    self.open_inbuilt_image(target, true);
                } else {
                    self.step_image_viewer(0);
                }
            }
            6 => {
                if let Some(e) = cur {
                    self.open_inbuilt_video(e.path);
                }
            }
            7 => self.copy_to_clipboard(),
            8 => self.cut_to_clipboard(),
            9 => self.paste_clipboard(),
            10 => {
                if let Some(e) = cur {
                    self.modal = Some(Modal::Prompt {
                        kind: PromptKind::Rename(e.path),
                        title: "Rename".to_string(),
                        input: e.name,
                    });
                }
            }
            11 => self.trigger_delete(!self.config.behavior.use_trash),
            12 => {
                if let Some(e) = cur {
                    if !e.is_dir {
                        self.pending_external = Some(ExternalCmd::Editor {
                            editor: self.config.behavior.editor.clone(),
                            file: e.path,
                        });
                    } else {
                        self.toast("Select a file to edit", true);
                    }
                }
            }
            13 => {
                if let Some(e) = cur {
                    match open_xdg(&e.path) {
                        Ok(_) => self.toast(format!("Opened \"{}\" externally", e.name), false),
                        Err(err) => self.toast(err, true),
                    }
                }
            }
            14 => self.open_disk_usage(cwd, true),
            15 => self.open_trash_bin(),
            _ => {}
        }
    }

    pub fn run_command(&mut self, raw: &str) {
        let cmd = raw.trim();
        if cmd.is_empty() {
            return;
        }
        let mut parts = cmd.splitn(2, ' ');
        let verb = parts.next().unwrap_or("");
        let arg = parts.next().unwrap_or("").trim();

        match verb {
            "q" | "quit" => self.should_quit = true,
            "settings" | "set" => {
                self.modal = Some(Modal::Settings {
                    tab: SettingsTab::Appearance,
                    cursor: 0,
                    rebinding: false,
                });
            }
            "help" => {
                self.modal = Some(Modal::Help {
                    query: String::new(),
                    scroll: 0,
                });
            }
            "hidden" => {
                self.config.appearance.show_hidden = !self.config.appearance.show_hidden;
                let _ = self.config.save();
                self.reload_dir();
                let state = if self.config.appearance.show_hidden { "shown" } else { "hidden" };
                self.toast(format!("Hidden files: {state}"), false);
            }
            "theme" => {
                if let Some(t) = ThemePreset::from_name(arg) {
                    self.config.appearance.theme = t;
                    let _ = self.config.save();
                    self.request_preview();
                    self.toast(format!("Theme: {}", t.label()), false);
                } else {
                    self.toast("Themes: graphite, arch, catppuccin, gruvbox, nord, mono", true);
                }
            }
            "sort" => {
                if let Some(s) = SortBy::from_name(arg) {
                    self.config.sorting.by = s;
                    let _ = self.config.save();
                    self.reload_dir();
                    self.toast(format!("Sort: {}", s.label()), false);
                } else {
                    self.toast("Sort by: name, size, modified, extension", true);
                }
            }
            "cd" => {
                let target = if arg == "~" || arg.is_empty() {
                    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/".into()))
                } else if let Some(rest) = arg.strip_prefix("~/") {
                    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/".into())).join(rest)
                } else {
                    let p = PathBuf::from(arg);
                    if p.is_absolute() { p } else { self.cwd.join(p) }
                };
                self.change_dir(target);
            }
            "trash" => self.open_trash_bin(),
            "trash-empty" => match empty_trash() {
                Ok(m) => self.toast(m, false),
                Err(e) => self.toast(e, true),
            },
            "du" | "disk" => self.open_disk_usage(self.cwd.clone(), true),
            _ => self.toast(format!("Unknown command: :{cmd}"), true),
        }
    }

    pub fn submit_prompt(&mut self, kind: PromptKind, input: String) {
        match kind {
            PromptKind::NewFile => {
                let p = self.cwd.join(input.trim());
                match fs::OpenOptions::new().create_new(true).write(true).open(&p) {
                    Ok(_) => {
                        self.push_undo(UndoOp::Created { paths: vec![p.clone()] });
                        self.toast(format!("Created {}", p.file_name().unwrap_or_default().to_string_lossy()), false);
                        self.reload_dir();
                    }
                    Err(e) => self.toast(e.to_string(), true),
                }
            }
            PromptKind::NewDir => {
                let p = self.cwd.join(input.trim());
                match create_dir_safe(&p) {
                    Ok(_) => {
                        self.push_undo(UndoOp::Created { paths: vec![p.clone()] });
                        self.toast(format!("Created directory {}", p.file_name().unwrap_or_default().to_string_lossy()), false);
                        self.reload_dir();
                    }
                    Err(e) => self.toast(e, true),
                }
            }
            PromptKind::Rename(old) => {
                if let Some(parent) = old.parent() {
                    let new_name = input.trim();
                    let new_p = parent.join(new_name);
                    let old_name = old.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    match fs::rename(&old, &new_p) {
                        Ok(_) => {
                            self.push_undo(UndoOp::Rename { from: new_p, to: old });
                            self.toast(format!("Renamed \"{old_name}\" -> \"{new_name}\""), false);
                            self.reload_dir();
                        }
                        Err(e) => self.toast(e.to_string(), true),
                    }
                }
            }
            PromptKind::EditorCmd => {
                if !input.trim().is_empty() {
                    self.config.behavior.editor = input.trim().to_string();
                    let _ = self.config.save();
                    self.toast("Editor updated", false);
                }
            }
            PromptKind::Filter => {
                self.filter_query = input;
                self.apply_filter();
            }
            PromptKind::FuzzySearch => {
                let cwd = self.cwd.clone();
                let tx = self.tx.clone();
                let q = input;
                thread::spawn(move || {
                    let results = fuzzy_find(&cwd, &q).unwrap_or_default();
                    let _ = tx.send(BgEvent::FuzzyResults { query: q, results });
                });
            }
            PromptKind::CommandPalette => self.run_command(&input),
        }
    }

    pub fn settings_item_count(tab: SettingsTab) -> usize {
        match tab {
            SettingsTab::Appearance => 5,
            SettingsTab::Behavior => 6,
            SettingsTab::Media => 7,
            SettingsTab::Sorting => 4,
            SettingsTab::Keybindings => KEYBIND_META.len(),
        }
    }

    pub fn activate_settings_item(&mut self, tab: SettingsTab, cursor: usize) {
        match tab {
            SettingsTab::Appearance => match cursor {
                0 => {
                    let idx = ThemePreset::ALL.iter().position(|&t| t == self.config.appearance.theme).unwrap_or(0);
                    self.config.appearance.theme = ThemePreset::ALL[(idx + 1) % ThemePreset::ALL.len()];
                    self.request_preview();
                }
                1 => self.config.appearance.nerd_icons = !self.config.appearance.nerd_icons,
                2 => {
                    self.config.appearance.show_hidden = !self.config.appearance.show_hidden;
                    self.reload_dir();
                }
                3 => self.config.appearance.show_borders = !self.config.appearance.show_borders,
                4 => {
                    self.config.appearance.pane_ratios = if self.config.appearance.pane_ratios == [20, 35, 45] {
                        [15, 50, 35]
                    } else if self.config.appearance.pane_ratios == [15, 50, 35] {
                        [15, 40, 45]
                    } else {
                        [20, 35, 45]
                    };
                }
                _ => {}
            },
            SettingsTab::Behavior => match cursor {
                0 => self.config.behavior.show_permissions = !self.config.behavior.show_permissions,
                1 => self.config.behavior.show_size = !self.config.behavior.show_size,
                2 => self.config.behavior.show_timestamps = !self.config.behavior.show_timestamps,
                3 => self.config.behavior.confirm_delete = !self.config.behavior.confirm_delete,
                4 => self.config.behavior.use_trash = !self.config.behavior.use_trash,
                5 => {
                    self.modal = Some(Modal::Prompt {
                        kind: PromptKind::EditorCmd,
                        title: "Default Editor ($EDITOR)".to_string(),
                        input: self.config.behavior.editor.clone(),
                    });
                    return;
                }
                _ => {}
            },
            SettingsTab::Media => match cursor {
                0 => {
                    const VIEWERS: [&str; 4] = ["swayimg", "imv", "feh", "xdg-open"];
                    let cur = self.config.media.image_viewer.as_str();
                    let next = VIEWERS.iter().position(|&v| v == cur).map(|i| VIEWERS[(i + 1) % VIEWERS.len()]).unwrap_or("swayimg");
                    self.config.media.image_viewer = next.to_string();
                }
                1 => {
                    const PLAYERS: [&str; 3] = ["mpv", "vlc", "xdg-open"];
                    let cur = self.config.media.video_player.as_str();
                    let next = PLAYERS.iter().position(|&v| v == cur).map(|i| PLAYERS[(i + 1) % PLAYERS.len()]).unwrap_or("mpv");
                    self.config.media.video_player = next.to_string();
                }
                2 => self.config.media.mpv_loop = !self.config.media.mpv_loop,
                3 => self.config.media.mpv_mute = !self.config.media.mpv_mute,
                4 => self.config.media.mpv_hwdec = !self.config.media.mpv_hwdec,
                5 => {
                    self.config.media.slideshow_seconds = match self.config.media.slideshow_seconds {
                        1 => 2,
                        2 => 3,
                        3 => 5,
                        5 => 10,
                        _ => 1,
                    };
                }
                6 => {
                    let idx = ImagePreviewMode::ALL.iter().position(|&m| m == self.config.behavior.image_preview).unwrap_or(0);
                    self.config.behavior.image_preview = ImagePreviewMode::ALL[(idx + 1) % ImagePreviewMode::ALL.len()];
                    self.request_preview();
                }
                _ => {}
            },
            SettingsTab::Sorting => match cursor {
                0 => {
                    let idx = SortBy::ALL.iter().position(|&s| s == self.config.sorting.by).unwrap_or(0);
                    self.config.sorting.by = SortBy::ALL[(idx + 1) % SortBy::ALL.len()];
                    self.reload_dir();
                }
                1 => {
                    self.config.sorting.dirs_first = !self.config.sorting.dirs_first;
                    self.reload_dir();
                }
                2 => {
                    self.config.sorting.case_sensitive = !self.config.sorting.case_sensitive;
                    self.reload_dir();
                }
                3 => {
                    self.config.sorting.reverse = !self.config.sorting.reverse;
                    self.reload_dir();
                }
                _ => {}
            },
            SettingsTab::Keybindings => {
                self.modal = Some(Modal::Settings {
                    tab,
                    cursor,
                    rebinding: true,
                });
                return;
            }
        }
        let _ = self.config.save();
    }
}
