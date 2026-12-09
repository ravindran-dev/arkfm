use crate::config::{Config, ImagePreviewMode, SortBy, KEYBIND_META};
use crate::fs_ops::{
    self, copy_paths, create_dir_safe, delete_permanent, disk_usage, empty_trash, extract_archive,
    fuzzy_find, git_status, is_image_file, is_video_file, list_removable_drives, mount_drive,
    mount_mtp_drive, move_paths, open_image, open_terminal, open_xdg, pacman_owner,
    read_dir_sorted, run_transfer_job, scan_transfer_sources, toggle_executable, trash_paths,
    unmount_drive, DriveInfo, DuplicatePolicy, Entry, TransferFilter, TransferItem, TransferOrg,
    TransferProgress, TransferScanSummary, CANCEL_KEEP, CANCEL_NONE, CANCEL_ROLLBACK,
};
use crate::media::{decode_image_halfblocks, encode_png_bytes, is_kitty, HalfBlockRows, VideoSession};
use crate::preview::{instant_placeholder, load_preview, PreviewContent};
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
    Transfer,
    Keybindings,
}

impl SettingsTab {
    pub const ALL: [SettingsTab; 6] = [
        SettingsTab::Appearance,
        SettingsTab::Behavior,
        SettingsTab::Media,
        SettingsTab::Sorting,
        SettingsTab::Transfer,
        SettingsTab::Keybindings,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SettingsTab::Appearance => "Appearance",
            SettingsTab::Behavior => "Behavior",
            SettingsTab::Media => "Media",
            SettingsTab::Sorting => "Sorting",
            SettingsTab::Transfer => "Transfer",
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
    PhotoTransferDest,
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
        cached: bool,
    },
    TrashBin {
        items: Vec<crate::fs_ops::TrashItem>,
        cursor: usize,
    },
    Drives {
        drives: Vec<DriveInfo>,
        cursor: usize,
    },
    PhotoTransfer {
        sources: Vec<PathBuf>,
        source_label: String,
        dest_candidates: Vec<(String, PathBuf)>,
        dest_idx: usize,
        filter: TransferFilter,
        org: TransferOrg,
        is_move: bool,
        dup: DuplicatePolicy,
        row_cursor: usize,
        scanning: bool,
        items: Vec<TransferItem>,
        total_bytes: u64,
        photo_count: usize,
        video_count: usize,
        other_count: usize,
    },
    TransferProgress {
        progress: TransferProgress,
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
        mtime: Option<std::time::SystemTime>,
    },
    PreviewLoaded {
        req_id: u64,
        path: PathBuf,
        size: u64,
        content: PreviewContent,
    },
    FuzzyResults {
        query: String,
        results: Vec<PathBuf>,
    },
    DiskUsageReady {
        req_id: u64,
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
    DrivesLoaded(Vec<DriveInfo>),
    DriveMounted {
        label: String,
        mount_point: PathBuf,
        open_after: bool,
        open_transfer: bool,
    },
    TransferScanned {
        filter: TransferFilter,
        summary: TransferScanSummary,
    },
    TransferUpdate(TransferProgress),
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
    dmon_palette: PathBuf,
    dmon_theme_mtime: Option<std::time::SystemTime>,
    dmon_theme: Option<Theme>,
    last_theme_check: Instant,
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
    pub preview_cache: HashMap<(PathBuf, u64), PreviewContent>,
    pub pending_preview: Option<(u64, PathBuf, u64, Instant)>,
    disk_cache: HashMap<PathBuf, (Vec<crate::fs_ops::DiskEntry>, u64, Instant)>,
    disk_scan_id: u64,
    pub disk_scan_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub drives: Vec<DriveInfo>,
    pub known_drive_keys: HashSet<String>,
    pub initial_drives_loaded: bool,
    pub last_drive_refresh: Instant,
    pub cwd_mtime: Option<std::time::SystemTime>,
    pub last_dir_watch: Instant,
    pub pending_focus_name: Option<String>,
    pub preserve_sel_on_load: bool,
    pub active_transfer: Option<TransferProgress>,
    pub transfer_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicU8>>,
    pub pending_transfer_draft: Option<Modal>,
    pub video_session: Option<VideoSession>,
    pub tx: Sender<BgEvent>,
}

impl App {
    pub fn new(start_dir: PathBuf, tx: Sender<BgEvent>) -> Self {
        let config = Config::load();
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        let mut bookmarks = vec![
            ("Home".into(), home.clone()),
            ("Desktop".into(), home.join("Desktop")),
            ("Documents".into(), home.join("Documents")),
            ("Downloads".into(), home.join("Downloads")),
            ("Music".into(), home.join("Music")),
            ("Pictures".into(), home.join("Pictures")),
            ("Videos".into(), home.join("Videos")),
        ];
        if home.join("photo").is_dir() {
            bookmarks.push(("Photo".into(), home.join("photo")));
        }
        bookmarks.push(("/etc".into(), PathBuf::from("/etc")));
        bookmarks.push(("/mnt".into(), PathBuf::from("/mnt")));

        let dmon_palette = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"))
            .join("dmon/theme/arkfm.toml");
        let dmon_theme_mtime = fs::metadata(&dmon_palette).and_then(|meta| meta.modified()).ok();
        let dmon_theme = Theme::from_dmon(&dmon_palette);
        let mut app = Self {
            config,
            dmon_palette,
            dmon_theme_mtime,
            dmon_theme,
            last_theme_check: Instant::now(),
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
            preview_cache: HashMap::new(),
            pending_preview: None,
            disk_cache: HashMap::new(),
            disk_scan_id: 0,
            disk_scan_cancel: None,
            drives: Vec::new(),
            known_drive_keys: HashSet::new(),
            initial_drives_loaded: false,
            last_drive_refresh: Instant::now() - Duration::from_secs(60),
            cwd_mtime: None,
            last_dir_watch: Instant::now(),
            pending_focus_name: None,
            preserve_sel_on_load: false,
            active_transfer: None,
            transfer_cancel: None,
            pending_transfer_draft: None,
            video_session: None,
            tx,
        };
        app.refresh_drives(true);
        app.reload_dir();
        app
    }

    pub fn theme(&self) -> Theme {
        if self.config.appearance.theme == ThemePreset::Dmon {
            if let Some(theme) = &self.dmon_theme {
                return theme.clone();
            }
        }
        Theme::from_preset(self.config.appearance.theme)
    }

    pub fn tick_theme(&mut self) {
        if self.config.appearance.theme != ThemePreset::Dmon
            || self.last_theme_check.elapsed() < Duration::from_millis(500)
        {
            return;
        }
        self.last_theme_check = Instant::now();
        let modified = fs::metadata(&self.dmon_palette).and_then(|meta| meta.modified()).ok();
        if modified != self.dmon_theme_mtime {
            if let Some(theme) = Theme::from_dmon(&self.dmon_palette) {
                self.dmon_theme = Some(theme);
                self.dmon_theme_mtime = modified;
                self.preview_cache.clear();
                let scroll = self.preview_scroll;
                self.request_preview();
                self.preview_scroll = scroll;
            }
        }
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
        self.reload_dir_opts(false, false);
    }

    pub fn reload_dir_opts(&mut self, preserve_cursor: bool, preserve_selection: bool) {
        self.pending_focus_name = if preserve_cursor {
            self.current_entry().map(|e| e.name.clone())
        } else {
            None
        };
        self.preserve_sel_on_load = preserve_selection;
        self.dir_req_id += 1;
        let req_id = self.dir_req_id;
        let cwd = self.cwd.clone();
        let show_hidden = self.config.appearance.show_hidden;
        let sort = self.config.sorting.clone();
        let tx = self.tx.clone();
        if self.last_drive_refresh.elapsed() >= Duration::from_secs(3) {
            self.refresh_drives(false);
        }

        thread::spawn(move || {
            let entries = read_dir_sorted(&cwd, show_hidden, &sort);
            let left_entries = cwd
                .parent()
                .and_then(|p| read_dir_sorted(p, show_hidden, &sort).ok())
                .unwrap_or_default();
            let git = git_status(&cwd);
            let disk = disk_usage(&cwd);
            let mtime = fs::metadata(&cwd).and_then(|m| m.modified()).ok();
            let _ = tx.send(BgEvent::DirLoaded {
                req_id,
                cwd,
                entries,
                left_entries,
                git,
                disk,
                mtime,
            });
        });
    }

    pub fn force_refresh(&mut self) {
        self.disk_cache.clear();
        self.image_cache.clear();
        self.preview_cache.clear();
        self.refresh_drives(true);
        self.reload_dir_opts(true, true);
        self.toast("Refreshed directory & devices", false);
    }

    pub fn tick_dir_watch(&mut self) {
        if self.last_dir_watch.elapsed() < Duration::from_millis(1500) {
            return;
        }
        self.last_dir_watch = Instant::now();
        if let Some(prev_mt) = self.cwd_mtime {
            if let Ok(cur_mt) = fs::metadata(&self.cwd).and_then(|m| m.modified()) {
                if cur_mt != prev_mt {
                    self.disk_cache.remove(&self.cwd);
                    self.reload_dir_opts(true, true);
                }
            }
        }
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
        if let Some(focus_name) = self.pending_focus_name.take() {
            if let Some(pos) = self
                .filtered
                .iter()
                .position(|&ri| self.entries[ri].name == focus_name)
            {
                self.cursor = pos;
            }
        }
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
        self.pending_preview = None;
        let Some(entry) = self.current_entry().cloned() else {
            self.preview = PreviewContent::Empty("(empty directory)".to_string());
            return;
        };
        let path = entry.path.clone();
        let size = entry.size;

        if let Some(cached) = self.preview_cache.get(&(path.clone(), size)) {
            self.preview = cached.clone();
            self.prefetch_next_preview();
            return;
        }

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

        // Immediately show in-memory metadata so right pane never lags with stale previous file
        self.preview = instant_placeholder(&entry);
        // Debounce slow disk/USB probing (45ms) while user taps rapidly across entries
        self.pending_preview = Some((req_id, path, size, Instant::now()));
    }

    pub fn tick_preview(&mut self) {
        let Some((req_id, _, _, queued_at)) = &self.pending_preview else {
            return;
        };
        if req_id != &self.prev_req_id {
            self.pending_preview = None;
            return;
        }
        if queued_at.elapsed() < Duration::from_millis(45) {
            return;
        }
        let Some((req_id, path, size, _)) = self.pending_preview.take() else {
            return;
        };
        self.spawn_preview_load(req_id, path, size);
    }

    fn spawn_preview_load(&self, req_id: u64, path: PathBuf, size: u64) {
        let show_hidden = self.config.appearance.show_hidden;
        let sort = self.config.sorting.clone();
        let img_mode = self.config.behavior.image_preview;
        let theme = self.theme();
        let tx = self.tx.clone();

        thread::spawn(move || {
            let content = load_preview(&path, show_hidden, &sort, img_mode, &theme);
            let _ = tx.send(BgEvent::PreviewLoaded {
                req_id,
                path,
                size,
                content,
            });
        });
    }

    fn prefetch_next_preview(&self) {
        if self.cwd.to_string_lossy().contains("/gvfs/") {
            return;
        }
        for offset in [1isize, -1] {
            let idx = self.cursor as isize + offset;
            if idx < 0 || idx as usize >= self.filtered.len() {
                continue;
            }
            let real_i = self.filtered[idx as usize];
            let ent = &self.entries[real_i];
            if ent.is_dir || self.preview_cache.contains_key(&(ent.path.clone(), ent.size)) {
                continue;
            }
            self.spawn_preview_load(0, ent.path.clone(), ent.size);
            break;
        }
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
                mtime,
            } => {
                if req_id != self.dir_req_id || cwd != self.cwd {
                    return;
                }
                self.cwd_mtime = mtime;
                let preserve_sel = self.preserve_sel_on_load;
                self.preserve_sel_on_load = false;
                match entries {
                    Ok(list) => {
                        let unchanged = preserve_sel
                            && list.len() == self.entries.len()
                            && list.iter().zip(self.entries.iter()).all(|(a, b)| {
                                a.name == b.name && a.size == b.size && a.modified == b.modified
                            });
                        self.entries = list;
                        self.left_entries = left_entries;
                        self.git_info = git;
                        self.disk_info = disk;
                        if preserve_sel {
                            let valid: HashSet<PathBuf> =
                                self.entries.iter().map(|e| e.path.clone()).collect();
                            self.selected.retain(|p| valid.contains(p));
                        } else {
                            self.selected.clear();
                            self.visual_anchor = None;
                        }
                        if !unchanged {
                            self.apply_filter();
                        } else {
                            self.pending_focus_name = None;
                        }
                    }
                    Err(err) => self.toast(err, true),
                }
            }
            BgEvent::PreviewLoaded {
                req_id,
                path,
                size,
                content,
            } => {
                if self.preview_cache.len() >= 128 {
                    self.preview_cache.clear();
                }
                self.preview_cache.insert((path.clone(), size), content.clone());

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
                    self.prefetch_next_preview();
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
                req_id,
                root,
                items,
                total_size,
                done,
            } => {
                if req_id != self.disk_scan_id {
                    return;
                }
                if done {
                    self.disk_scan_cancel = None;
                    self.disk_cache.insert(root.clone(), (items.clone(), total_size, Instant::now()));
                }
                if let Some(Modal::DiskUsage {
                    root: cur_root,
                    items: previous_items,
                    cursor,
                    ..
                }) = &self.modal
                {
                    if *cur_root == root {
                        let selected = previous_items.get(*cursor).and_then(|previous| {
                            items.iter().position(|entry| entry.path == previous.path)
                        });
                        let cursor = selected.unwrap_or_else(|| (*cursor).min(items.len().saturating_sub(1)));
                        self.modal = Some(Modal::DiskUsage {
                            root,
                            items,
                            total_size,
                            cursor,
                            scanning: !done,
                            cached: false,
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
            BgEvent::DrivesLoaded(drives) => {
                let new_keys: HashSet<String> = drives.iter().map(|d| d.unique_key()).collect();
                let added_idx = if self.initial_drives_loaded {
                    drives.iter().position(|d| !self.known_drive_keys.contains(&d.unique_key()))
                } else {
                    None
                };
                self.known_drive_keys = new_keys;
                self.drives = drives.clone();

                if !self.initial_drives_loaded {
                    self.initial_drives_loaded = true;
                    if let Some(d) = drives.iter().find(|d| d.is_mtp || d.mount_point.is_some()) {
                        self.toast(
                            format!("Device ready: {} (press U for Drives / P to transfer)", d.display_name()),
                            false,
                        );
                    }
                } else if let Some(idx) = added_idx {
                    let name = drives[idx].display_name();
                    self.toast(format!("Connected: {name}"), false);
                    if self.config.transfer.auto_popup_on_connect && self.modal.is_none() {
                        self.modal = Some(Modal::Drives {
                            drives: drives.clone(),
                            cursor: idx,
                        });
                    }
                }

                if let Some(Modal::Drives { cursor, .. }) = &self.modal {
                    let clamped = if drives.is_empty() {
                        0
                    } else {
                        (*cursor).min(drives.len() - 1)
                    };
                    self.modal = Some(Modal::Drives {
                        drives,
                        cursor: clamped,
                    });
                }
            }
            BgEvent::DriveMounted {
                label,
                mount_point,
                open_after,
                open_transfer,
            } => {
                self.toast(format!("Mounted {label} at {}", mount_point.display()), false);
                self.refresh_drives(true);
                if open_transfer {
                    self.open_photo_transfer(Some(vec![mount_point]), None);
                } else if open_after {
                    self.modal = None;
                    self.change_dir(mount_point);
                }
            }
            BgEvent::TransferScanned { filter, summary } => {
                if let Some(Modal::PhotoTransfer {
                    sources,
                    source_label,
                    dest_candidates,
                    dest_idx,
                    filter: cur_filter,
                    org,
                    is_move,
                    dup,
                    row_cursor,
                    ..
                }) = self.modal.take()
                {
                    if cur_filter == filter {
                        self.modal = Some(Modal::PhotoTransfer {
                            sources,
                            source_label,
                            dest_candidates,
                            dest_idx,
                            filter,
                            org,
                            is_move,
                            dup,
                            row_cursor,
                            scanning: false,
                            items: summary.items,
                            total_bytes: summary.total_bytes,
                            photo_count: summary.photo_count,
                            video_count: summary.video_count,
                            other_count: summary.other_count,
                        });
                    } else {
                        self.modal = Some(Modal::PhotoTransfer {
                            sources,
                            source_label,
                            dest_candidates,
                            dest_idx,
                            filter: cur_filter,
                            org,
                            is_move,
                            dup,
                            row_cursor,
                            scanning: true,
                            items: Vec::new(),
                            total_bytes: 0,
                            photo_count: 0,
                            video_count: 0,
                            other_count: 0,
                        });
                    }
                }
            }
            BgEvent::TransferUpdate(prog) => {
                if prog.done {
                    self.active_transfer = None;
                    self.transfer_cancel = None;
                    if matches!(self.modal, Some(Modal::TransferProgress { .. })) {
                        self.modal = None;
                    }
                } else {
                    self.active_transfer = Some(prog.clone());
                    if matches!(self.modal, Some(Modal::TransferProgress { .. })) {
                        self.modal = Some(Modal::TransferProgress { progress: prog });
                    }
                }
            }
            BgEvent::RefreshNeeded => {
                self.disk_cache.clear();
                self.preview_cache.clear();
                self.reload_dir_opts(true, true);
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
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(CANCEL_NONE));
        self.transfer_cancel = Some(std::sync::Arc::clone(&cancel));
        let is_move = op == ClipOp::Cut;
        let opts = self.config.transfer.clone();
        let title = if is_move {
            format!("Moving {desc}")
        } else {
            format!("Copying {desc}")
        };
        let init_prog = TransferProgress {
            job_title: title.clone(),
            phase: "Scanning...".into(),
            dest_dir: dest.clone(),
            current_file: "Preparing...".into(),
            files_done: 0,
            files_total: sources.len(),
            bytes_done: 0,
            bytes_total: 0,
            skipped: 0,
            speed_bps: 0.0,
            eta_secs: 0,
            done: false,
        };
        self.active_transfer = Some(init_prog.clone());
        self.modal = Some(Modal::TransferProgress { progress: init_prog });

        thread::spawn(move || {
            let summary = scan_transfer_sources(&sources, TransferFilter::AllFiles);
            if summary.items.is_empty() {
                let res = match op {
                    ClipOp::Copy => copy_paths(&sources, &dest),
                    ClipOp::Cut => move_paths(&sources, &dest),
                };
                let _ = tx.send(BgEvent::TransferUpdate(TransferProgress {
                    job_title: title,
                    phase: "Committed".into(),
                    dest_dir: dest,
                    current_file: "Done".into(),
                    files_done: 0,
                    files_total: 0,
                    bytes_done: 0,
                    bytes_total: 0,
                    skipped: 0,
                    speed_bps: 0.0,
                    eta_secs: 0,
                    done: true,
                }));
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
                return;
            }

            let res = run_transfer_job(
                title,
                summary.items,
                dest,
                TransferOrg::PreserveTree,
                is_move,
                DuplicatePolicy::Rename,
                opts,
                cancel,
                |p| {
                    let _ = tx.send(BgEvent::TransferUpdate(p));
                },
            );
            match res {
                Ok(out) => {
                    let verb = if out.partial_kept {
                        "Partially kept"
                    } else if is_move {
                        "Moved"
                    } else {
                        "Copied"
                    };
                    let undo = if is_move {
                        UndoOp::Moved { pairs: out.pairs }
                    } else {
                        UndoOp::Created {
                            paths: out.pairs.into_iter().map(|(_, dst)| dst).collect(),
                        }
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

    pub fn tick_drives(&mut self) {
        if self.last_drive_refresh.elapsed() >= Duration::from_secs(2) {
            self.refresh_drives(false);
        }
    }

    pub fn refresh_drives(&mut self, force: bool) {
        if !force && self.last_drive_refresh.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.last_drive_refresh = Instant::now();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let drives = list_removable_drives();
            let _ = tx.send(BgEvent::DrivesLoaded(drives));
        });
    }

    pub fn open_drives_modal(&mut self) {
        self.drives = list_removable_drives();
        self.known_drive_keys = self.drives.iter().map(|d| d.unique_key()).collect();
        self.initial_drives_loaded = true;
        self.last_drive_refresh = Instant::now();
        self.modal = Some(Modal::Drives {
            drives: self.drives.clone(),
            cursor: 0,
        });
    }

    pub fn activate_drive(&mut self, drive: DriveInfo) {
        self.mount_drive_impl(drive, true, false);
    }

    pub fn mount_and_transfer_drive(&mut self, drive: DriveInfo) {
        self.mount_drive_impl(drive, false, true);
    }

    fn mount_drive_impl(&mut self, drive: DriveInfo, open_after: bool, open_transfer: bool) {
        let label = drive.display_name();
        if let Some(mp) = drive.mount_point.clone() {
            if drive.healthy {
                if open_transfer {
                    self.open_photo_transfer(Some(vec![mp]), None);
                } else {
                    self.modal = None;
                    self.change_dir(mp);
                }
                return;
            }
        }
        let tx = self.tx.clone();
        let timeout_secs = self.config.transfer.mount_timeout_secs;
        let retries = self.config.transfer.retry_count;
        if let Some(uri) = drive.uri {
            let unix_dev = drive.unix_device;
            self.toast(format!("Connecting {label} (MTP)..."), false);
            thread::spawn(move || match mount_mtp_drive(&uri, unix_dev.as_deref(), timeout_secs, retries) {
                Ok(mp) => {
                    let _ = tx.send(BgEvent::DriveMounted {
                        label,
                        mount_point: mp,
                        open_after,
                        open_transfer,
                    });
                }
                Err(e) => {
                    let _ = tx.send(BgEvent::ToastMsg { message: e, is_error: true });
                }
            });
            return;
        }
        let Some(dev) = drive.dev_path else {
            self.toast("Cannot mount: no device path or URI", true);
            return;
        };
        self.toast(format!("Mounting {label}..."), false);
        thread::spawn(move || match mount_drive(&dev, timeout_secs, retries) {
            Ok(mp) => {
                let _ = tx.send(BgEvent::DriveMounted {
                    label,
                    mount_point: mp,
                    open_after,
                    open_transfer,
                });
            }
            Err(e) => {
                let _ = tx.send(BgEvent::ToastMsg { message: e, is_error: true });
            }
        });
    }

    pub fn unmount_drive_entry(&mut self, drive: DriveInfo, power_off: bool) {
        let label = drive.display_name();
        self.cancel_disk_usage();
        if let Some(mp) = &drive.mount_point {
            if let Some(prev) = &self.prev_dir {
                if prev.starts_with(mp) {
                    self.prev_dir = None;
                }
            }
            if self.cwd.starts_with(mp) {
                let home = std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("/"));
                self.change_dir(home);
            }
        }
        let timeout_secs = self.config.transfer.mount_timeout_secs;
        let tx = self.tx.clone();
        thread::spawn(move || match unmount_drive(&drive, power_off, timeout_secs) {
            Ok(msg) => {
                let _ = tx.send(BgEvent::ToastMsg { message: msg, is_error: false });
                let drives = list_removable_drives();
                let _ = tx.send(BgEvent::DrivesLoaded(drives));
            }
            Err(e) => {
                let _ = tx.send(BgEvent::ToastMsg {
                    message: format!("{label}: {e}"),
                    is_error: true,
                });
            }
        });
    }

    pub fn open_photo_transfer(&mut self, custom_sources: Option<Vec<PathBuf>>, custom_dest: Option<PathBuf>) {
        let sources = custom_sources.unwrap_or_else(|| {
            if !self.selected.is_empty() {
                self.selected.iter().cloned().collect()
            } else {
                vec![self.cwd.clone()]
            }
        });
        let source_label = if sources.len() == 1 {
            sources[0].display().to_string()
        } else {
            format!("{} selected items", sources.len())
        };

        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        let mut dest_candidates: Vec<(String, PathBuf)> = Vec::new();
        for d in &self.drives {
            if let Some(mp) = &d.mount_point {
                let tag = if d.is_mtp { "Phone" } else { "USB" };
                dest_candidates.push((format!("{tag}: {}", d.display_name()), mp.clone()));
            }
        }
        if home.join("photo").is_dir() {
            dest_candidates.push(("~/photo".into(), home.join("photo")));
        }
        dest_candidates.push(("~/Pictures/Imports".into(), home.join("Pictures").join("Imports")));
        dest_candidates.push(("~/Pictures".into(), home.join("Pictures")));
        dest_candidates.push(("~/Videos".into(), home.join("Videos")));
        if !dest_candidates.iter().any(|(_, p)| *p == self.cwd) {
            dest_candidates.push(("Current Folder".into(), self.cwd.clone()));
        }
        if let Some(cd) = custom_dest {
            if let Some(pos) = dest_candidates.iter().position(|(_, p)| *p == cd) {
                dest_candidates.swap(0, pos);
            } else {
                dest_candidates.insert(0, ("Custom".into(), cd));
            }
        }

        // Smart default destination: if source is on a removable/MTP drive, prefer local ~/photo or ~/Pictures/Imports.
        // If source is local and a USB drive is mounted, prefer the USB drive.
        let src_is_external = sources.iter().any(|s| {
            let p = s.to_string_lossy();
            p.starts_with("/run/media/") || p.starts_with("/media/") || p.contains("/gvfs/")
        });
        let mut dest_idx = 0usize;
        if src_is_external {
            if let Some(pos) = dest_candidates.iter().position(|(l, _)| l == "~/photo" || l == "~/Pictures/Imports") {
                dest_idx = pos;
            }
        }

        let filter = TransferFilter::PhotosAndVideos;
        let modal = Modal::PhotoTransfer {
            sources: sources.clone(),
            source_label,
            dest_candidates,
            dest_idx,
            filter,
            org: TransferOrg::ByDate,
            is_move: false,
            dup: DuplicatePolicy::SkipSameSize,
            row_cursor: 0,
            scanning: true,
            items: Vec::new(),
            total_bytes: 0,
            photo_count: 0,
            video_count: 0,
            other_count: 0,
        };
        self.modal = Some(modal);
        self.spawn_transfer_scan(sources, filter);
    }

    pub fn spawn_transfer_scan(&self, sources: Vec<PathBuf>, filter: TransferFilter) {
        let tx = self.tx.clone();
        thread::spawn(move || {
            let summary = scan_transfer_sources(&sources, filter);
            let _ = tx.send(BgEvent::TransferScanned { filter, summary });
        });
    }

    pub fn start_photo_transfer(&mut self) {
        let Some(Modal::PhotoTransfer {
            dest_candidates,
            dest_idx,
            org,
            is_move,
            dup,
            scanning,
            items,
            total_bytes,
            ..
        }) = self.modal.clone()
        else {
            return;
        };
        if scanning {
            self.toast("Still scanning source files...", false);
            return;
        }
        if items.is_empty() {
            self.toast("No matching files found to transfer", true);
            return;
        }
        let Some((dest_label, dest_dir)) = dest_candidates.get(dest_idx).cloned() else {
            return;
        };
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(CANCEL_NONE));
        self.transfer_cancel = Some(std::sync::Arc::clone(&cancel));
        let opts = self.config.transfer.clone();

        let verb = if is_move { "Moving" } else { "Transferring" };
        let title = format!("{verb} {} files -> {dest_label}", items.len());
        let init_prog = TransferProgress {
            job_title: title.clone(),
            phase: "Preparing...".into(),
            dest_dir: dest_dir.clone(),
            current_file: "Starting...".into(),
            files_done: 0,
            files_total: items.len(),
            bytes_done: 0,
            bytes_total: total_bytes,
            skipped: 0,
            speed_bps: 0.0,
            eta_secs: 0,
            done: false,
        };
        self.active_transfer = Some(init_prog.clone());
        self.modal = Some(Modal::TransferProgress { progress: init_prog });

        let tx = self.tx.clone();
        thread::spawn(move || {
            let res = run_transfer_job(title, items, dest_dir, org, is_move, dup, opts, cancel, |p| {
                let _ = tx.send(BgEvent::TransferUpdate(p));
            });
            match res {
                Ok(out) => {
                    let transferred = out.pairs.len();
                    let undo = if is_move {
                        UndoOp::Moved { pairs: out.pairs }
                    } else {
                        UndoOp::Created {
                            paths: out.pairs.into_iter().map(|(_, dst)| dst).collect(),
                        }
                    };
                    let _ = tx.send(BgEvent::PushUndo(undo));
                    let msg = if out.partial_kept {
                        format!("Stopped early: kept {transferred} transferred file(s)")
                    } else if out.skipped > 0 {
                        format!(
                            "Committed {transferred} file(s), skipped {} identical",
                            out.skipped
                        )
                    } else {
                        format!("Committed {transferred} file(s)")
                    };
                    let _ = tx.send(BgEvent::ToastMsg {
                        message: msg,
                        is_error: false,
                    });
                    let _ = tx.send(BgEvent::RefreshNeeded);
                }
                Err(e) => {
                    let _ = tx.send(BgEvent::ToastMsg { message: e, is_error: true });
                }
            }
        });
    }

    pub fn cancel_transfer(&mut self, rollback: bool) {
        if let Some(flag) = self.transfer_cancel.take() {
            let mode = if rollback { CANCEL_ROLLBACK } else { CANCEL_KEEP };
            flag.store(mode, std::sync::atomic::Ordering::Relaxed);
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
        self.disk_scan_id += 1;
        if let Some(flag) = self.disk_scan_cancel.take() {
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    pub fn open_disk_usage(&mut self, root: PathBuf, force_rescan: bool) {
        self.cancel_disk_usage();
        let req_id = self.disk_scan_id;
        self.disk_cache.retain(|_, (_, _, at)| at.elapsed() < Duration::from_secs(30));
        if !force_rescan {
            if let Some((items, total_size, _)) = self.disk_cache.get(&root).cloned() {
                self.modal = Some(Modal::DiskUsage {
                    root,
                    items,
                    total_size,
                    cursor: 0,
                    scanning: false,
                    cached: true,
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
            cached: false,
        });
        let tx = self.tx.clone();
        thread::spawn(move || {
            fs_ops::scan_disk_usage_stream(&root, cancel, |items, total_size, done| {
                let _ = tx.send(BgEvent::DiskUsageReady {
                    req_id,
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
            14 => self.open_disk_usage(cwd, false),
            15 => self.open_trash_bin(),
            16 => self.open_drives_modal(),
            17 => self.open_photo_transfer(None, None),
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
                    self.toast("Themes: dmon, graphite, arch, catppuccin, gruvbox, nord, mono", true);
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
            "du" | "disk" => self.open_disk_usage(self.cwd.clone(), false),
            "r" | "refresh" | "reload" => self.force_refresh(),
            "drives" | "usb" | "pendrive" => self.open_drives_modal(),
            "transfer" | "photos" | "import" => self.open_photo_transfer(None, None),
            "progress" => {
                if let Some(p) = self.active_transfer.clone() {
                    self.modal = Some(Modal::TransferProgress { progress: p });
                } else {
                    self.toast("No active file transfer", false);
                }
            }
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
            PromptKind::PhotoTransferDest => {
                let raw = input.trim();
                let expanded = if let Some(rest) = raw.strip_prefix("~/") {
                    let home = std::env::var_os("HOME")
                        .map(PathBuf::from)
                        .unwrap_or_else(|| PathBuf::from("/"));
                    home.join(rest)
                } else {
                    PathBuf::from(raw)
                };
                if let Some(Modal::PhotoTransfer {
                    sources,
                    source_label,
                    mut dest_candidates,
                    filter,
                    org,
                    is_move,
                    dup,
                    row_cursor,
                    scanning,
                    items,
                    total_bytes,
                    photo_count,
                    video_count,
                    other_count,
                    ..
                }) = self.pending_transfer_draft.take()
                {
                    let idx = if !raw.is_empty() {
                        if let Some(pos) = dest_candidates.iter().position(|(_, p)| *p == expanded) {
                            pos
                        } else {
                            dest_candidates.insert(0, ("Custom".into(), expanded));
                            0
                        }
                    } else {
                        0
                    };
                    self.modal = Some(Modal::PhotoTransfer {
                        sources,
                        source_label,
                        dest_candidates,
                        dest_idx: idx,
                        filter,
                        org,
                        is_move,
                        dup,
                        row_cursor,
                        scanning,
                        items,
                        total_bytes,
                        photo_count,
                        video_count,
                        other_count,
                    });
                }
            }
        }
    }

    pub fn settings_item_count(tab: SettingsTab) -> usize {
        match tab {
            SettingsTab::Appearance => 5,
            SettingsTab::Behavior => 6,
            SettingsTab::Media => 7,
            SettingsTab::Sorting => 4,
            SettingsTab::Transfer => 9,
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
            SettingsTab::Transfer => match cursor {
                0 => self.config.transfer.verify_after_copy = !self.config.transfer.verify_after_copy,
                1 => self.config.transfer.atomic_staging = !self.config.transfer.atomic_staging,
                2 => self.config.transfer.two_phase_move = !self.config.transfer.two_phase_move,
                3 => self.config.transfer.auto_rollback_on_fail = !self.config.transfer.auto_rollback_on_fail,
                4 => self.config.transfer.sync_on_commit = !self.config.transfer.sync_on_commit,
                5 => self.config.transfer.check_free_space = !self.config.transfer.check_free_space,
                6 => self.config.transfer.auto_popup_on_connect = !self.config.transfer.auto_popup_on_connect,
                7 => {
                    self.config.transfer.retry_count = match self.config.transfer.retry_count {
                        0 => 1,
                        1 => 2,
                        2 => 3,
                        _ => 0,
                    };
                }
                8 => {
                    self.config.transfer.mount_timeout_secs = match self.config.transfer.mount_timeout_secs {
                        10 => 15,
                        15 => 25,
                        25 => 45,
                        _ => 10,
                    };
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
